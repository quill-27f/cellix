//! A remote workspace passes this as a single command to an SSH server or a
//! trusted PTY connector. No shell text is ever typed into a login prompt.
use std::path::PathBuf;

pub fn vitrine() -> PathBuf {
    // Finder-launched applications may not have /usr/local/bin on PATH.
    let installed = PathBuf::from("/Applications/Vitrine.app/Contents/MacOS/vitrine");
    if cfg!(target_os = "macos") && installed.is_file() {
        installed
    } else {
        "vitrine".into()
    }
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

pub fn command(mode: &[&str], theme: &str, directory: &str) -> Option<String> {
    if directory.trim().is_empty() || directory.chars().any(char::is_control) {
        return None;
    }
    let script = quote(&format!(
        "export CELLIX_DESKTOP_PIXELS={}\n{INSTALL}",
        u8::from(cfg!(unix))
    ));
    let version = quote(env!("CARGO_PKG_VERSION"));
    let flags = mode.iter().map(|s| quote(s)).collect::<Vec<_>>().join(" ");
    Some(format!(
        "exec sh -c {script} cellix-desktop {version} {flags} {} {}",
        quote(theme),
        remote_path(directory)
    ))
}

// Keep paths and workspace arguments outside the script. Restrict the release
// and digest to the matching version and architecture. Unpack only the binary
// to a fresh private directory on the destination filesystem, then rename it.
// Concurrent clients may download the same release but never see half a file.
const INSTALL: &str = r#"
fail() {
    printf '\033]777;cellix;1;%s\033\\' "$1"
    exit 78
}
version=$1
shift
matches() {
    [ "$("$1" --version 2>/dev/null)" = "cellix $version" ] &&
        "$1" --help 2>/dev/null | grep -F -- '--desktop-attach ' >/dev/null
}
if command -v cellix >/dev/null 2>&1 && matches cellix; then
    exec cellix "$@"
fi
case "$(uname -s):$(uname -m)" in
    Linux:x86_64|Linux:amd64) arch=x86_64 ;;
    Linux:aarch64|Linux:arm64) arch=aarch64 ;;
    *) fail unsupported ;;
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
        curl -q --proto '=https' --proto-redir '=https' -fsSL --connect-timeout 8 \
            --max-time "$2" -o "$tmp/$1" "$url/$1"
    }
    printf 'Installing Cellix %s for this account…\n' "$version"
    fetch checksums.txt 15 || fail install
    expected=$(awk -v file="$asset" 'NF == 2 && $2 == file { n++; digest = $1 }
        END { if (n != 1) exit 1; print digest }' "$tmp/checksums.txt") || fail integrity
    case "$expected" in *[!0-9a-f]*|'') fail integrity ;; esac
    [ "${#expected}" -eq 64 ] || fail integrity
    fetch "$asset" 90 || fail install
    actual=$(sha256sum < "$tmp/$asset") || fail install
    [ "${actual%% *}" = "$expected" ] || fail integrity
    tar -xzOf "$tmp/$asset" ./cellix > "$tmp/cellix" && chmod 700 "$tmp/cellix" || fail install
    matches "$tmp/cellix" || fail integrity
    mv -f "$tmp/cellix" "$binary" || fail install
)
if ! matches "$binary"; then
    install_cli || exit 78
fi
export PATH="$dest:$PATH"
exec "$binary" "$@"
"#;

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

    pub(crate) fn executable(root: &Path, name: &str, body: &str) {
        let path = root.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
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
                --help) echo "cellix --desktop-attach TOKEN dark|light|auto FOLDER" ;;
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
