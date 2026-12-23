//! A remote workspace passes this as a single command to an SSH server or a
//! trusted PTY connector. No shell text is ever typed into a login prompt.
use std::path::PathBuf;

#[cfg(test)]
thread_local! {
    pub static TEST_SSH_PATH: std::cell::RefCell<Option<std::ffi::OsString>> =
        const { std::cell::RefCell::new(None) };
    /// The Vitrine a test's guests are reached through: never the person's own.
    pub static TEST_VITRINE: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

pub fn vitrine() -> PathBuf {
    #[cfg(test)]
    if let Some(program) = TEST_VITRINE.with(|program| program.borrow().clone()) {
        return program;
    }
    // Finder-launched applications may not have /usr/local/bin on PATH.
    let installed = PathBuf::from("/Applications/Vitrine.app/Contents/MacOS/vitrine");
    if cfg!(target_os = "macos") && installed.is_file() {
        installed
    } else {
        "vitrine".into()
    }
}

#[derive(Clone, Copy)]
pub enum Purpose {
    Workspace {
        keepalive: u8,
        automatic: bool,
        attach: bool,
    },
    Shell {
        keepalive: Option<u8>,
    },
    Folders,
    /// A workspace spoken to over the protocol (`cellix attach --stdio`): an exec channel
    /// with no terminal, so the stream is clean binary.
    Stream {
        keepalive: u8,
        automatic: bool,
    },
}

// All dynamic values are positional parameters. Detect the installed Vitrine's
// capabilities in the child, outside the UI thread. The interactive console
// gets no command or password arguments. Desktop waits for shell readiness.
const VITRINE: &str = r#"
set -eu
# Per-PTY challenge, never inherited by a transport or a probe.
challenge=${CELLIX_CONSOLE_CHALLENGE:-}
expected=${CELLIX_CONSOLE_GUEST:-}
occupied=${CELLIX_CONSOLE_OCCUPIED:-}
unset CELLIX_CONSOLE_CHALLENGE CELLIX_CONSOLE_GUEST CELLIX_CONSOLE_OCCUPIED
v=$1
machine=$2
user=$3
purpose=$4
shift 4
for remote do :; done
clear_askpass() {
    unset CELLIX_ASKPASS_ADDR CELLIX_ASKPASS_TOKEN SSH_ASKPASS SSH_ASKPASS_REQUIRE
}
probe() (
    clear_askpass
    "$v" "$@" </dev/null 2>/dev/null
)
native() {
    clear_askpass
    exec "$v" connect "$machine" "$@"
}
reach=$(probe __reach "$machine") || reach=
case "$reach" in
    *console=1*) console=yes ;;
    *console=0*) console=no ;;
    *) console=unknown ;;
esac
identify_guest() {
    id=$(probe inspect --json "$machine" |
        /usr/bin/plutil -extract id raw -o - - 2>/dev/null |
        tr '[:upper:]' '[:lower:]') || id=
    case "$id" in ''|*[!a-z0-9._-]*) id= ;; esac
}
console_login() {
    clear_askpass
    if [ -n "$expected" ] && [ -n "$challenge" ]; then
        identify_guest
        if [ "$id" = "$expected" ]; then
            printf '\033]777;cellix;1;login;%s\033\\' "$challenge"
        fi
    fi
    if [ "$purpose" = workspace ]; then
        printf '\033]777;cellix;1;console\033\\'
    fi
    exec "$v" console "$machine"
}
# Interactive opens use the console. Background discovery and reconnects
# pinned to a broker require a command channel and must never take it over.
if [ "$console" = yes ] && [ "$occupied" != yes ]; then
    case "$purpose" in shell|workspace) console_login ;; esac
fi
help=$(probe connect --help) || help=
if [ -z "$user" ]; then
    case "$help" in
        *--command*) native --command "$remote" ;;
        *'[COMMAND]'*|*'<COMMAND>'*) native "$remote" ;;
    esac
fi
case "$reach" in
    *ssh=0*) ssh=no ;;
    *ssh=1*) ssh=yes ;;
    *) if [ -n "$help" ] && ! probe ssh --help >/dev/null; then ssh=no; else ssh=yes; fi ;;
esac
if [ "$occupied" != yes ] && [ "$purpose" = shell ] && [ "$console" = unknown ] && [ -n "$help" ]; then native; fi
if [ "$ssh" = no ]; then
    case "$purpose" in
        folders|attach) echo 'This guest needs an SSH server or a command-capable Vitrine connection.' >&2; exit 69 ;;
    esac
    if [ "$occupied" = yes ]; then
        echo 'A terminal or a workspace already holds this console. For sharing, start a workspace first with Python 3 available in the guest.' >&2
        exit 69
    fi
    if [ "$console" = yes ]; then console_login; fi
    if [ -n "$help" ]; then
        clear_askpass
        if [ "$purpose" = workspace ]; then printf '\033]777;cellix;1;console\033\\'; fi
        native
    fi
    echo 'No SSH server or console is available in this guest.' >&2
    exit 69
fi
if [ -n "${CELLIX_ASKPASS_TOKEN:-}" ]; then
    # Vitrine 0.4.3 sets accept-new before our options, which OpenSSH
    # reads first. Do not send a saved password on first contact.
    identify_guest
    if [ -z "$id" ] || ! /usr/bin/ssh-keygen -F "vitrine-$id" -f "$HOME/.ssh/known_hosts" >/dev/null 2>&1; then
        clear_askpass
        case "$purpose" in folders|attach) set -- -o BatchMode=yes "$@" ;; esac
    fi
fi
if [ -n "$user" ]; then exec "$v" ssh -l "$user" "$machine" "$@"; fi
exec "$v" ssh "$machine" "$@"
"#;

pub fn transport(
    alias: &str,
    guest: bool,
    purpose: Purpose,
    remote: &str,
) -> Option<std::process::Command> {
    transport_via(alias, guest, purpose, remote, &vitrine())
}

fn transport_via(
    alias: &str,
    guest: bool,
    purpose: Purpose,
    remote: &str,
    program: &std::path::Path,
) -> Option<std::process::Command> {
    use std::process::Command;
    let valid = |s: &str| !s.is_empty() && !s.starts_with('-') && !s.chars().any(char::is_control);
    if !valid(alias) {
        return None;
    }
    let (mode, keepalive, batch) = match purpose {
        Purpose::Workspace {
            keepalive,
            automatic,
            attach,
        } => (
            if attach { "attach" } else { "workspace" },
            Some(keepalive),
            automatic,
        ),
        Purpose::Shell { keepalive } => ("shell", keepalive, false),
        Purpose::Folders => ("folders", None, true),
        Purpose::Stream {
            keepalive,
            automatic,
        } => ("attach", Some(keepalive), automatic),
    };
    let login = crate::credentials::SshLogin::saved(alias, guest);
    let destination = login.as_ref().map(|login| login.destination(alias));
    let alias = destination.as_deref().unwrap_or(alias);
    let mut cmd = if guest {
        let (machine, user) = crate::credentials::vitrine_target(alias);
        if !valid(machine) || user.is_some_and(|s| !valid(s)) {
            return None;
        }
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", VITRINE, "cellix-vitrine"])
            .arg(program)
            .args([machine, user.unwrap_or(""), mode]);
        cmd
    } else {
        if !alias
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.:@%+[]".contains(&c))
        {
            return None;
        }
        Command::new("ssh")
    };
    #[cfg(test)]
    if !guest && let Some(path) = TEST_SSH_PATH.with(|path| path.borrow().clone()) {
        cmd.env("PATH", path);
    }
    if matches!(purpose, Purpose::Folders) {
        cmd.args(["-T", "-o", "ConnectTimeout=8"]);
    } else {
        cmd.arg(if matches!(purpose, Purpose::Stream { .. }) {
            "-T"
        } else {
            "-tt"
        });
        if let Some(seconds) = keepalive {
            cmd.args([
                "-o",
                &format!("ServerAliveInterval={seconds}"),
                "-o",
                "ServerAliveCountMax=3",
                "-o",
                "ConnectTimeout=10",
            ]);
        }
    }
    let saved = login.is_some_and(|login| login.enable(&mut cmd));
    if batch && !saved {
        cmd.args(["-o", "BatchMode=yes"]);
    }
    if batch || saved {
        cmd.args(["-o", "StrictHostKeyChecking=yes"]);
    }
    if !guest {
        cmd.arg(alias);
    }
    cmd.arg(remote);
    Some(cmd)
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn remote_path(directory: &str) -> String {
    match directory.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None if directory == "~" => "\"$HOME\"".to_owned(),
        None => quote(directory),
    }
}

/// `cellix server ARGS [FOLDER]` on another machine, through the install its sessions go
/// through, so it's Desktop's own version of Cellix that answers (#107, #116).
pub fn server_command(args: &[&str], folder: Option<&str>) -> String {
    let mut words: Vec<String> = std::iter::once("server")
        .chain(args.iter().copied())
        .map(quote)
        .collect();
    // After `--`, so a folder named like a flag (`--all`) is only a folder; a Cellix there from
    // before it refuses `--` rather than take the folder for a flag.
    if let Some(folder) = folder {
        words.push(quote("--"));
        words.push(remote_path(folder));
    }
    install_command(&words.join(" "), "", false)
}

pub fn command(mode: &[&str], theme: &str, directory: &str) -> Option<String> {
    Some(install_command(
        &arguments(mode, theme, directory)?,
        "",
        false,
    ))
}

pub fn legacy_command(mode: &[&str], theme: &str, directory: &str) -> Option<String> {
    let args = arguments(mode, theme, directory)?;
    Some(format!(
        r#"help=$(cellix --help </dev/null 2>/dev/null) || exit 78
case "$help" in
    *'--desktop-attach '*) export CELLIX_DESKTOP_PIXELS=1; exec cellix {args} ;;
    *) exit 78 ;;
esac"#
    ))
}

fn arguments(mode: &[&str], theme: &str, directory: &str) -> Option<String> {
    if directory.trim().is_empty() || directory.chars().any(char::is_control) {
        return None;
    }
    let flags = mode.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    Some(format!(
        "{flags} {} {}",
        quote(theme),
        remote_path(directory)
    ))
}

// After the list's start, name the home folder as the CLI names a workspace's
// (every link resolved), so Desktop can tell a Cellix running at home from a
// workspace someone chose. Home becomes a workspace only when chosen.
const HOME_FRAME: &str =
    r#"printf '\000cellix-home-v1\000%s\000' "$(cd -P -- "$HOME" 2>/dev/null && pwd -P)""#;

/// The list of running workspaces, after the home folder and each of
/// `folders` (the folders Desktop knows on this machine, as they were typed or
/// picked) with its links resolved: a workspace is known by that folder, so one
/// reached through a link, or through a home that is one, is the same workspace.
pub fn sessions_command(folders: &[String]) -> String {
    let mut frames = HOME_FRAME.to_owned();
    for folder in folders
        .iter()
        .filter(|f| !f.trim().is_empty() && f.len() <= 4096 && !f.chars().any(char::is_control))
        .take(128)
    {
        frames.push_str(&format!(
            "\nprintf '\\000cellix-folder-v1\\000%s\\000%s\\000' {} \"$(cd -P -- {} 2>/dev/null && pwd -P)\"",
            quote(folder),
            remote_path(folder)
        ));
    }
    install_command("--desktop-sessions", &frames, false)
}

// Keep the signed-in guest's single command inside the line editor's limit.
// Strip comments from our two constant programs before inserting any arguments.
fn program(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') || line.trim() == "# console launch")
        .collect::<Vec<_>>()
        .join("\n")
}

fn install_command(arguments: &str, console: &str, interactive: bool) -> String {
    let script = quote(&format!(
        "export CELLIX_DESKTOP_PIXELS={}\n{}",
        u8::from(cfg!(unix)),
        program(INSTALL).replace("# console launch", console)
    ));
    let version = quote(env!("CARGO_PKG_VERSION"));
    let name = if interactive {
        "cellix-console"
    } else {
        "cellix-desktop"
    };
    format!("exec sh -c {script} {name} {version} {arguments}")
}

// At a confirmed shell prompt only. Send one bounded line so the
// login shell never interprets fragments or interpolates a folder name.
pub fn console_line(theme: &str, directory: &str, picker: bool, challenge: &str) -> Option<String> {
    let mode = if picker {
        "--desktop-pick"
    } else {
        "--desktop"
    };
    let args = arguments(&[mode], theme, directory)?;
    // Only the interactive console has to carry several PTYs. Preserve the
    // normal single-client launch on minimal guests and for very long paths.
    let launch = format!(
        "if [ -t 0 ] && python3 -Ic 'import pty, termios, os; os.set_blocking' 2>/dev/null; then exec python3 -Ic {} {} \"$@\"; fi",
        quote(&program(include_str!("terminal/console.py"))),
        quote(challenge)
    );
    let script = |launch| install_command(&args, launch, true);
    pack(&script(&launch)).or_else(|| pack(&script("")))
}

fn pack(script: &str) -> Option<String> {
    use base64::Engine;
    use std::io::Write;
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(script.as_bytes()).ok()?;
    let payload = base64::engine::general_purpose::STANDARD.encode(gzip.finish().ok()?);
    // The guest may run fish or another shell without POSIX command
    // substitution. Only sh interprets the decoder. The payload is base64.
    let line = format!(
        r#"sh -c 's=$(printf %s "$1"|base64 -d|gzip -dc) && [ -n "$s" ] && exec sh -c "$s"; printf "\033]777;cellix;1;bootstrap\033\\\\"' sh {payload}"#
    );
    (line.len() < 4000).then_some(line)
}

// Keep paths and workspace arguments outside the script. Restrict the release
// and digest to the matching version and architecture. Unpack only the binary
// to a fresh private directory on the destination filesystem, then rename it.
// Concurrent clients may download the same release but never see half a file.
pub const NEEDS_TERMINAL: i32 = 79;
pub const LOCAL_PROBE: &str = r#"
case "$("$1" --help </dev/null 2>/dev/null)" in
  *"attach --stdio"*) exec "$@" ;;
  *) exit 79 ;;
esac
"#;

const INSTALL: &str = r#"
fail() {
    printf '\033]777;cellix;1;%s\033\\' "$1"
    exit 78
}
version=$1
shift
mode=$1
# Over the protocol stdout carries nothing but its frames: everything said on the way, an
# install's progress and a failure's report included, goes to stderr, and the CLI is given
# stdout back as it starts.
if [ "$mode" = attach ]; then
    exec 3>&1 1>&2
fi
step() {
    if [ -t 0 ] && [ "$0" = cellix-console ]; then printf '\033]777;cellix;1;%s\033\\' "$1"; fi
}
step checking
matches() {
    [ "$("$1" --version 2>/dev/null)" = "cellix $version" ] || return 1
    help=$("$1" --help 2>/dev/null) || return 1
    printf '%s\n' "$help" | grep -F -- '--desktop-attach ' >/dev/null || return 1
    if [ "$mode" = attach ]; then
        printf '%s\n' "$help" | grep -F -- 'attach --stdio' >/dev/null || return 1
    fi
    # An old CLI treats an unknown flag as a path and opens the editor.
    if [ "$mode" = --desktop-sessions ] || [ "$mode" = --desktop-pick ]; then
        printf '%s\n' "$help" | grep -F -- "$mode" >/dev/null || return 1
    fi
    # One from before `cellix server` opens `server` and `restart` as files.
    if [ "$mode" = server ]; then
        printf '%s\n' "$help" | grep -F -- 'cellix server restart' >/dev/null || return 1
    fi
}
launch() {
    step opening
    if [ "$mode" = --desktop-sessions ]; then
        printf '\000cellix-sessions-v1\000'
    fi
    # console launch
    if [ "$mode" = attach ]; then
        exec "$@" 1>&3 3>&-
    fi
    exec "$@"
}
# An existing desktop-capable command on PATH may be the only one this
# account can run. Check before sending it any new flags. A PTY launch must
# probe again since this is a fresh SSH connection.
if [ "$mode" = attach ] && command -v cellix >/dev/null 2>&1; then
    help=$(cellix --help </dev/null 2>/dev/null) || help=
    case "$help" in
        *'attach --stdio'*) ;;
        *'--desktop-attach '*) exit 79 ;;
    esac
fi
if command -v cellix >/dev/null 2>&1 && matches cellix; then
    launch cellix "$@"
fi
case "$(uname -s):$(uname -m)" in
    Linux:x86_64|Linux:amd64) arch=x86_64 ;;
    Linux:aarch64|Linux:arm64) arch=aarch64 ;;
    *) if [ "$0" = cellix-console ]; then fail architecture; fi; fail unsupported ;;
esac
case "$HOME" in /*) ;; *) fail install ;; esac
target="$arch-unknown-linux-musl"
dest="$HOME/.local/share/cellix/desktop/v$version/$target"
binary="$dest/cellix"
install_cli() (
    umask 077
    mkdir -p "$dest" && [ ! -L "$dest" ] && [ ! -d "$binary" ] || fail install
    tmp=$(mktemp -d "$dest/.install.XXXXXXXX") || fail install
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' HUP INT TERM
    asset="cellix-$target.tar.gz"
    url="https://github.com/quill-27f/cellix/releases/download/v$version"
    fetch() {
        status=$(curl -q --proto '=https' --proto-redir '=https' -fsSL --connect-timeout 8 \
            --max-time "$2" -w '%{http_code}' -o "$tmp/$1" "$url/$1") || {
            if [ "$status" = 404 ]; then fail unpublished; fi
            fail download
        }
    }
    printf 'Installing Cellix %s for this account…\n' "$version"
    step downloading
    fetch checksums.txt 15 || fail install
    expected=$(awk -v file="$asset" 'NF == 2 && $2 == file { n++; digest = $1 }
        END { if (n != 1) exit 1; print digest }' "$tmp/checksums.txt") || fail integrity
    case "$expected" in *[!0-9a-f]*|'') fail integrity ;; esac
    [ "${#expected}" -eq 64 ] || fail integrity
    fetch "$asset" 90 || fail install
    step verifying
    actual=$(sha256sum < "$tmp/$asset") || fail install
    [ "${actual%% *}" = "$expected" ] || fail integrity
    tar -xzOf "$tmp/$asset" ./cellix > "$tmp/cellix" && chmod 700 "$tmp/cellix" || fail install
    matches "$tmp/cellix" || {
        if [ "$mode" = --desktop-sessions ]; then fail version; fi
        fail integrity
    }
    mv -f "$tmp/cellix" "$binary" || fail install
)
if ! matches "$binary"; then
    install_cli || exit 78
fi
export PATH="$dest:$PATH"
launch "$binary" "$@"
"#;

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

    pub(crate) fn executable(root: &Path, name: &str, body: &str) {
        // A concurrent test can fork while fs::write holds the executable
        // open. On Linux the child's inherited writer makes even the next
        // probe fail with ETXTBSY (shell exit 126). Open it only in a
        // dedicated child and publish a fresh inode after the writer exits.
        let staging = tempfile::tempdir_in(root).unwrap();
        let script = staging.path().join("script");
        let status = Command::new("/bin/sh")
            .args(["-c", r#"printf '#!/bin/sh\n%s\n' "$2" > "$1""#, "fixture"])
            .arg(&script)
            .arg(body)
            .status()
            .unwrap();
        assert!(status.success());
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        fs::rename(script, root.join(name)).unwrap();
    }

    /// The helper rides one typed line, and a guest's line editor limits it (4000 here). A
    /// helper grown past it made the launch fall back, silently, to the one-Cellix path with no
    /// console to carry anything (#179): ports are a module Desktop sends over the console.
    #[test]
    fn the_console_line_carries_the_helper_within_the_line_limit() {
        use base64::Engine;
        use std::io::Read;
        let line = console_line("dark", "~/dev/some-folder", false, &"c".repeat(32)).unwrap();
        assert!(line.len() < 4000, "{} characters", line.len());
        let payload = line.rsplit(' ').next().unwrap();
        let gz = base64::engine::general_purpose::STANDARD
            .decode(payload.trim_end_matches('\''))
            .unwrap();
        let mut script = String::new();
        flate2::read::GzDecoder::new(&gz[..])
            .read_to_string(&mut script)
            .unwrap();
        assert!(
            script.contains("exec python3 -Ic"),
            "the helper is in the line"
        );
        eprintln!("console line: {} of 4000 characters", line.len());
    }

    #[test]
    fn replacing_a_fixture_works_while_a_child_still_holds_the_old_writer() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("vitrine");
        let _writer = fs::File::create(&path).unwrap();
        executable(root.path(), "vitrine", "printf '%s' \"$1\"");
        let out = Command::new(path).arg("ready").output().unwrap();
        assert!(out.status.success());
        assert_eq!(out.stdout, b"ready");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_a_matching_console_can_offer_a_login() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("vitrine");
        executable(
            root.path(),
            "vitrine",
            r#"
[ -z "$CELLIX_CONSOLE_CHALLENGE$CELLIX_CONSOLE_GUEST" ] || exit 74
case "$1" in
    __reach) echo "ssh=1 console=$CONSOLE" ;;
    inspect) [ "$2" = --json ] && [ "$3" = "Lab VM" ] || exit 75
        echo '{"id":"VM-A"}' ;;
    console) printf 'Linux login: ' ;;
    ssh) printf 'ssh' ;;
    *) exit 2 ;;
esac
"#,
        );
        for purpose in [
            Purpose::Shell { keepalive: None },
            Purpose::Workspace {
                keepalive: 15,
                automatic: false,
                attach: false,
            },
        ] {
            for (id, console, allowed) in [
                ("vm-a", "1", true),
                ("vm-b", "1", false),
                ("vm-a", "0", false),
            ] {
                let out = transport_via("Lab VM", true, purpose, "pwd", &program)
                    .unwrap()
                    .env("CELLIX_CONSOLE_GUEST", id)
                    .env("CELLIX_CONSOLE_CHALLENGE", "fresh")
                    .env("CONSOLE", console)
                    .output()
                    .unwrap();
                assert!(out.status.success());
                let output = String::from_utf8(out.stdout).unwrap();
                assert_eq!(
                    output.starts_with("\x1b]777;cellix;1;login;fresh\x1b\\"),
                    allowed
                );
                if console == "0" {
                    assert_eq!(output, "ssh");
                } else {
                    assert!(output.ends_with("Linux login: "));
                }
            }
        }
    }

    #[test]
    fn vitrine_routes_remote_commands_and_never_types_into_a_console() {
        let root = tempfile::tempdir().unwrap();
        let executable_path = root.path().join("vitrine");
        executable(
            root.path(),
            "vitrine",
            r#"
case "$1 $2" in
    "connect --help")
        [ -z "$CELLIX_ASKPASS_TOKEN" ] || exit 92
        case "$TEST_ROUTE" in
            native) echo 'connect MACHINE --command COMMAND' ;;
            login) echo 'connect MACHINE' ;;
            *) exit 2 ;;
        esac
        exit ;;
    "__reach "*) case "$TEST_ROUTE" in
        login) echo 'ssh=0 console=0' ;;
        console) echo 'ssh=0 console=1' ;;
        old|native) echo 'ssh=1 console=0' ;;
        *) echo 'ssh=1 console=1' ;;
        esac
        exit ;;
    "inspect --json") exit 2 ;;
esac
[ -z "$CELLIX_ASKPASS_TOKEN" ] || exit 93
printf '<%s>' "$@"
"#,
        );
        let machine = "Fedora Dev $(false)";
        let remote = r#"exec sh -c 'printf %s "$1"' sh 'quoted path'"#;
        let run = |route: &str, alias: &str, purpose: Purpose| {
            let output = transport_via(alias, true, purpose, remote, &executable_path)
                .unwrap()
                .env("TEST_ROUTE", route)
                .env("CELLIX_ASKPASS_TOKEN", "test-token")
                .output()
                .unwrap();
            if !output.status.success() {
                eprintln!("{route} probe: {}", String::from_utf8_lossy(&output.stderr));
            }
            (
                output.status.code(),
                String::from_utf8(output.stdout).unwrap(),
            )
        };
        let open = Purpose::Workspace {
            keepalive: 15,
            automatic: false,
            attach: false,
        };
        let shell = Purpose::Shell { keepalive: None };
        for purpose in [open, shell, Purpose::Folders] {
            let (status, words) = run("native", machine, purpose);
            assert_eq!(status, Some(0));
            assert_eq!(words, format!("<connect><{machine}><--command><{remote}>"));
            let (status, words) = run("old", &format!("dev@{machine}"), purpose);
            assert_eq!(status, Some(0));
            assert!(
                words.starts_with("<ssh><-l><dev><Fedora Dev $(false)>"),
                "{words}"
            );
            assert!(words.ends_with(&format!("<{remote}>")));
            if matches!(purpose, Purpose::Folders) {
                assert!(words.contains("<-T>") && words.contains("<BatchMode=yes>"));
            } else {
                assert!(words.contains("<-tt>"));
            }
        }
        // A direct shell or minimal guest already occupies the only
        // console. Fall back only if a command route exists.
        for purpose in [open, shell] {
            for route in ["console", "both"] {
                let output = transport_via(machine, true, purpose, remote, &executable_path)
                    .unwrap()
                    .env("TEST_ROUTE", route)
                    .env("CELLIX_CONSOLE_OCCUPIED", "yes")
                    .output()
                    .unwrap();
                let words = String::from_utf8(output.stdout).unwrap();
                if route == "both" {
                    assert!(output.status.success() && words.starts_with("<ssh>"));
                } else {
                    assert_eq!(output.status.code(), Some(69));
                    assert!(words.is_empty());
                }
            }
        }
        // Both channels are reachable. A saved SSH username must not override
        // console preference, or leak a command/token into the interactive PTY.
        for alias in [machine, &format!("dev@{machine}")] {
            for purpose in [open, shell] {
                let (status, words) = run("both", alias, purpose);
                assert_eq!(status, Some(0));
                let marker = if matches!(purpose, Purpose::Workspace { .. }) {
                    "\x1b]777;cellix;1;console\x1b\\"
                } else {
                    ""
                };
                assert_eq!(words, format!("{marker}<console><{machine}>"));
            }
            let attach = Purpose::Workspace {
                keepalive: 15,
                automatic: true,
                attach: true,
            };
            for purpose in [attach, Purpose::Folders] {
                let (status, words) = run("both", alias, purpose);
                assert_eq!(status, Some(0));
                assert!(words.starts_with("<ssh>") && words.ends_with(&format!("<{remote}>")));
            }
        }
        for (route, verb) in [("console", "console"), ("login", "connect")] {
            for purpose in [open, shell] {
                let (status, words) = run(route, machine, purpose);
                assert_eq!(status, Some(0));
                assert!(words.ends_with(&format!("<{verb}><{machine}>")));
                assert!(!words.contains(remote));
            }
            assert_eq!(run(route, machine, Purpose::Folders).0, Some(69));
            assert_eq!(
                run(
                    route,
                    machine,
                    Purpose::Workspace {
                        keepalive: 15,
                        automatic: true,
                        attach: true
                    }
                )
                .0,
                Some(69)
            );
        }
    }

    const VERSION: &str = env!("CARGO_PKG_VERSION");
    const ASSET: &str = "cellix-x86_64-unknown-linux-musl.tar.gz";
    const TOKEN: &str = "1234567890abcdef1234567890abcdef";

    struct Fixture {
        root: tempfile::TempDir,
        home: PathBuf,
        cache: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let home = dir.join("home with 'quotes'");
            let cache = home.join(format!(
                ".local/share/cellix/desktop/v{VERSION}/x86_64-unknown-linux-musl/cellix"
            ));
            fs::create_dir(&home).unwrap();
            let package = dir.join("pack");
            fs::create_dir(&package).unwrap();
            executable(
                &package,
                "cellix",
                r#"case "$1" in
                --version) echo "cellix $VERSION" ;;
                --help) echo "cellix --desktop-attach TOKEN dark|light|auto FOLDER"
                        echo "cellix --desktop-pick THEME FOLDER"
                        echo "cellix --desktop-sessions" ;;
                --desktop-sessions) [ "$#" = 1 ] || exit 99
                                    echo '[]' ;;
                *) printf '%s\n' "$@" ;;
            esac"#,
            );
            let archive = dir.join(ASSET);
            assert!(
                Command::new("tar")
                    .arg("-czf")
                    .arg(&archive)
                    .arg("-C")
                    .arg(&package)
                    .arg("./cellix")
                    .status()
                    .unwrap()
                    .success()
            );
            let sha = Sha256::digest(fs::read(archive).unwrap());
            fs::write(dir.join("checksums.txt"), format!("{sha:x}  {ASSET}\n")).unwrap();
            executable(
                dir,
                "uname",
                r#"if [ "$1" = -s ]; then echo Linux; else echo x86_64; fi"#,
            );
            // Simulate an outdated global installation. It must not be overwritten.
            executable(
                dir,
                "cellix",
                r#"case "$1" in --version) echo "cellix 0.1.0" ;; *) exit 99 ;; esac"#,
            );
            executable(
                dir,
                "curl",
                r#"
                while [ "$1" != -o ]; do shift; done
                file=$2
                url=$3
                case "$url" in
                    "https://github.com/quill-27f/cellix/releases/download/v$VERSION/"*) ;;
                    *) exit 12 ;;
                esac
                printf '%s\n' "$url" >> "$ROOT/requests"
                cp "$ROOT/${url##*/}" "$file"
            "#,
            );
            if cfg!(target_os = "macos") {
                executable(dir, "sha256sum", "exec /usr/bin/shasum -a 256");
            }
            Self { root, home, cache }
        }

        fn run(&self) -> std::process::Output {
            let remote = command(
                &["--desktop-attach", TOKEN],
                "light",
                "~/Alice's $(echo hello)",
            )
            .unwrap();
            self.run_line(&remote)
        }

        fn run_line(&self, remote: &str) -> std::process::Output {
            Command::new("/bin/sh")
                .arg("-c")
                .arg(remote)
                .env_clear()
                .env(
                    "PATH",
                    format!("{}:/usr/bin:/bin", self.root.path().display()),
                )
                .env("HOME", &self.home)
                .env("ROOT", self.root.path())
                .env("VERSION", VERSION)
                .output()
                .unwrap()
        }
    }
    #[test]
    fn ssh_probes_an_older_cli_before_starting_it_on_a_terminal() {
        let f = Fixture::new();
        executable(
            f.root.path(),
            "cellix",
            r#"case "$1" in
            --help) echo "cellix --desktop-attach TOKEN dark|light|auto FOLDER" ;;
            --desktop-attach) printf '%s\n' "$@" ;;
            *) exit 95 ;;
        esac"#,
        );
        let probe = command(
            &["attach", "--stdio", "--runtime", TOKEN, "--theme"],
            "dark",
            "~/a b",
        )
        .unwrap();
        let out = f.run_line(&probe);
        assert!(out.stdout.is_empty());
        assert_eq!(out.status.code(), Some(NEEDS_TERMINAL));
        let pty = legacy_command(&["--desktop-attach", TOKEN], "dark", "~/a b").unwrap();
        let out = f.run_line(&pty);
        assert!(out.status.success());
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "--desktop-attach\n{TOKEN}\ndark\n{}/a b\n",
                f.home.display()
            )
        );
        assert!(!f.root.path().join("requests").exists());
    }

    #[test]
    fn machine_setup_installs_then_lists_sessions_without_launching_a_workspace() {
        let fixture = Fixture::new();
        let missing = Fixture::new();
        fs::remove_file(missing.root.path().join("cellix")).unwrap();
        let command = sessions_command(&[]);
        // The list's start, the machine's home with its links resolved, the list.
        let listed = |f: &Fixture| {
            let home = f.home.canonicalize().unwrap();
            let mut bytes = b"\0cellix-sessions-v1\0\0cellix-home-v1\0".to_vec();
            bytes.extend_from_slice(home.as_os_str().as_encoded_bytes());
            bytes.extend_from_slice(b"\0[]\n");
            bytes
        };
        let first_install = missing.run_line(&command);
        assert!(
            first_install.status.success() && first_install.stdout.ends_with(&listed(&missing)),
            "{first_install:?}"
        );
        let setup = fixture.run_line(&command);
        assert!(setup.status.success(), "{setup:?}");
        assert!(setup.stdout.ends_with(&listed(&fixture)));
        assert_eq!(fixture.run_line(&command).stdout, listed(&fixture));
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("requests"))
                .unwrap()
                .lines()
                .count(),
            2
        );
    }

    #[test]
    fn console_installs_before_selecting_a_folder_and_identifies_an_unpublished_release() {
        let line = console_line("dark", "~", true, TOKEN).unwrap();
        let fixture = Fixture::new();
        let installed = fixture.run_line(&line);
        assert!(installed.status.success(), "{installed:?}");
        let expected = format!("--desktop-pick\ndark\n{}\n", fixture.home.display());
        assert!(installed.stdout.ends_with(expected.as_bytes()));
        let missing = Fixture::new();
        executable(missing.root.path(), "curl", "printf 404; exit 22");
        let failure = missing.run_line(&line);
        assert_eq!(failure.status.code(), Some(78));
        assert!(
            failure
                .stdout
                .ends_with(b"\x1b]777;cellix;1;unpublished\x1b\\")
        );
        assert!(!missing.cache.exists());
    }

    #[test]
    fn console_update_launches_desktop_in_the_requested_folder() {
        let fixture = Fixture::new();
        let line = console_line("dark", "~/Alice's $(echo hello)", false, TOKEN).unwrap();
        assert!(!line.chars().any(char::is_control));
        let expected = format!(
            "--desktop\ndark\n{}/Alice's $(echo hello)\n",
            fixture.home.display()
        );
        let installed = fixture.run_line(&line);
        assert!(installed.status.success(), "{installed:?}");
        assert!(installed.stdout.ends_with(expected.as_bytes()));
        assert_eq!(fixture.run_line(&line).stdout, expected.as_bytes());
    }

    #[test]
    fn linux_installs_once_and_reuses_the_matching_cli_without_replaying_work() {
        let fixture = Fixture::new();
        let global = fixture.root.path().join("cellix");
        let before = fs::read(&global).unwrap();
        let expected = format!(
            "--desktop-attach\n{TOKEN}\nlight\n{}/Alice's $(echo hello)\n",
            fixture.home.display()
        );
        let installed = fixture.run();
        assert!(installed.status.success(), "{installed:?}");
        assert!(
            String::from_utf8(installed.stdout)
                .unwrap()
                .ends_with(&expected)
        );
        assert_eq!(fixture.run().stdout, expected.as_bytes());
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("requests"))
                .unwrap()
                .lines()
                .count(),
            2
        );
        // An older cached binary is replaced in place only after verification.
        fs::write(&fixture.cache, &before).unwrap();
        let updated = fixture.run();
        assert!(updated.status.success(), "{updated:?}");
        assert!(
            String::from_utf8(updated.stdout)
                .unwrap()
                .ends_with(&expected)
        );
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("requests"))
                .unwrap()
                .lines()
                .count(),
            4
        );
        assert_eq!(fs::read(&global).unwrap(), before);
        assert_eq!(
            fs::metadata(&fixture.cache).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn wrong_missing_or_duplicate_checksums_leave_existing_binaries_intact() {
        let fixture = Fixture::new();
        let dir = fixture.root.path();
        fs::create_dir_all(fixture.cache.parent().unwrap()).unwrap();
        let old = fs::read(dir.join("cellix")).unwrap();
        fs::copy(dir.join("cellix"), &fixture.cache).unwrap();
        let manifest = dir.join("checksums.txt");
        let valid = fs::read_to_string(&manifest).unwrap();
        for bad in [
            format!("{}  {ASSET}\n", "0".repeat(64)),
            valid.replace("x86_64", "aarch64"),
            valid.repeat(2),
        ] {
            fs::write(&manifest, bad).unwrap();
            let output = fixture.run();
            assert_eq!(output.status.code(), Some(78), "{output:?}");
            assert!(
                output
                    .stdout
                    .ends_with(b"\x1b]777;cellix;1;integrity\x1b\\")
            );
            assert_eq!(fs::read(&fixture.cache).unwrap(), old);
            assert_eq!(
                fs::read_dir(fixture.cache.parent().unwrap())
                    .unwrap()
                    .count(),
                1
            );
        }
    }
}
