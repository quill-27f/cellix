//! Desktop puts a Cellix of its own version on a remote machine, under
//! `~/.local/share/cellix/desktop`, and runs the workspace with it. The one `cargo install` put
//! there stayed as it was: the shell's `cellix` was older than the server, and cargo built the
//! same version again at each upgrade, minutes of it. So the copy Desktop installed brings
//! cargo's up to its own version, and says so in cargo's records, as cargo-binstall does.
//!
//! Only crates.io's own `cellix`, older than this one, not pinned to a version, and a plain file
//! where cargo put it. Anything else is left alone, and so is everything where a step fails.

use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

const SOURCES: [&str; 2] = [
    "(registry+https://github.com/rust-lang/crates.io-index)",
    "(sparse+https://index.crates.io/)",
];

/// Brings cargo's copy up to this one, where this is the copy Desktop installed.
pub(crate) fn bring_up() {
    let (Some(home), Ok(exe)) = (
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::current_exe(),
    ) else {
        return;
    };
    if !home.is_absolute() || !from_desktop(&exe, &home) {
        return;
    }
    let root = ["CARGO_INSTALL_ROOT", "CARGO_HOME"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|dir| !dir.is_empty()))
        .map_or_else(|| home.join(".cargo"), PathBuf::from);
    let _ = replace(&root, &exe, env!("CARGO_PKG_VERSION"));
}

fn from_desktop(exe: &Path, home: &Path) -> bool {
    let installed = home.join(".local/share/cellix/desktop");
    exe.starts_with(&installed)
        || (installed.canonicalize()).is_ok_and(|installed| exe.starts_with(installed))
}

/// Puts `exe`, of `version`, where cargo's older copy under `root` is. True once it's there and
/// cargo's records say so.
fn replace(root: &Path, exe: &Path, version: &str) -> io::Result<bool> {
    // Cargo holds both as it installs: one at work now is left to it.
    let (Some(mut v1), Some(mut v2)) = (
        held(&root.join(".crates.toml"))?,
        held(&root.join(".crates2.json"))?,
    ) else {
        return Ok(false);
    };
    let (toml, json) = (text(&mut v1)?, text(&mut v2)?);
    let Some((old, new)) = older(&json, version) else {
        return Ok(false);
    };
    let (Some(toml), Some(json)) = (renamed(&toml, &old, &new), renamed(&json, &old, &new)) else {
        return Ok(false);
    };
    let bin = root.join("bin/cellix");
    if !fs::symlink_metadata(&bin)?.is_file() {
        return Ok(false);
    }
    // Cargo's records are held, so one left here is of a copy that was stopped midway.
    let beside = root.join("bin/.cellix-desktop");
    let _ = fs::remove_file(&beside);
    let placed = place(exe, &beside, &bin);
    if placed.is_err() {
        let _ = fs::remove_file(&beside);
    }
    placed?;
    write(&mut v1, &toml)?;
    write(&mut v2, &json)?;
    Ok(true)
}

fn held(path: &Path) -> io::Result<Option<File>> {
    let file = match File::options().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(file.try_lock().is_ok().then_some(file))
}

fn text(file: &mut File) -> io::Result<String> {
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

/// Cargo's name for the package it installed, and the one it would have at `version`. None where
/// there's nothing of crates.io's older than that, or where its version was asked for exactly.
fn older(json: &str, version: &str) -> Option<(String, String)> {
    let records: serde_json::Value = serde_json::from_str(json).ok()?;
    let mut ours = (records.get("installs")?.as_object()?.iter())
        .filter(|(name, _)| name.starts_with("cellix "));
    let (name, install) = ours.next()?;
    if ours.next().is_some() || install.get("bins")? != &serde_json::json!(["cellix"]) {
        return None;
    }
    if (install.get("version_req").and_then(|v| v.as_str())).is_some_and(|v| v.starts_with('=')) {
        return None;
    }
    let (had, source) = name.strip_prefix("cellix ")?.split_once(' ')?;
    if !SOURCES.contains(&source) || numbers(had)? >= numbers(version)? {
        return None;
    }
    Some((name.clone(), format!("cellix {version} {source}")))
}

fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

/// `records` with the one key `old` as `new`, and everything else as it was.
fn renamed(records: &str, old: &str, new: &str) -> Option<String> {
    let (old, new) = (format!("\"{old}\""), format!("\"{new}\""));
    (records.matches(&old).count() == 1).then(|| records.replace(&old, &new))
}

/// Written whole beside it and then moved over it, so a `cellix` that runs keeps the file it has
/// and one that starts finds the old or the new.
fn place(exe: &Path, beside: &Path, bin: &Path) -> io::Result<()> {
    let mut to = File::options()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(beside)?;
    io::copy(&mut File::open(exe)?, &mut to)?;
    to.set_permissions(fs::Permissions::from_mode(0o755))?;
    to.sync_all()?;
    drop(to);
    fs::rename(beside, bin)
}

fn write(file: &mut File, text: &str) -> io::Result<()> {
    file.rewind()?;
    file.write_all(text.as_bytes())?;
    file.set_len(text.len() as u64)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER: &str = "cargo-ndk 4.1.2 (registry+https://github.com/rust-lang/crates.io-index)";

    /// A cargo folder holding `name` with `req`, and the new copy beside it.
    fn cargo(name: &str, req: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("bin")).unwrap();
        fs::write(root.join("bin/cellix"), "old").unwrap();
        fs::write(root.join("new"), "new").unwrap();
        fs::write(
            root.join(".crates.toml"),
            format!("[v1]\n\"{OTHER}\" = [\"cargo-ndk\"]\n\"{name}\" = [\"cellix\"]\n"),
        )
        .unwrap();
        fs::write(
            root.join(".crates2.json"),
            format!(
                r#"{{"installs":{{"{OTHER}":{{"version_req":null,"bins":["cargo-ndk"]}},"{name}":{{"version_req":{req},"bins":["cellix"],"features":[],"profile":"release","target":"aarch64-unknown-linux-gnu"}}}}}}"#
            ),
        )
        .unwrap();
        dir
    }

    fn records(root: &Path) -> [String; 3] {
        ["bin/cellix", ".crates.toml", ".crates2.json"]
            .map(|name| fs::read_to_string(root.join(name)).unwrap())
    }

    /// After Desktop updated a remote machine, `cargo install cellix` there built the same
    /// version again, and the shell's `cellix` was the old one.
    #[test]
    fn cargos_copy_follows_the_version_desktop_installed() {
        for source in SOURCES {
            let dir = cargo(&format!("cellix 0.41.9 {source}"), "null");
            let root = dir.path();
            let before = records(root);
            assert!(replace(root, &root.join("new"), "0.42.2").unwrap());
            let after = records(root);
            assert_eq!(after[0], "new");
            let mode = fs::metadata(root.join("bin/cellix")).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o755);
            for (before, after) in before[1..].iter().zip(&after[1..]) {
                assert_eq!(&before.replace("cellix 0.41.9 ", "cellix 0.42.2 "), after);
                assert!(after.contains("cellix 0.42.2 ") && after.contains(OTHER));
            }
            assert_eq!(fs::read_dir(root.join("bin")).unwrap().count(), 1);
            assert!(!replace(root, &root.join("new"), "0.42.2").unwrap(), "once");
        }
    }

    /// One from a folder or from git, one asked for by its exact version, one that's newer, a
    /// link, and one cargo is installing now are the person's as they are.
    #[test]
    fn a_cargo_copy_that_isnt_an_older_release_is_left_alone() {
        let crates = SOURCES[0];
        for (name, req) in [
            (
                "cellix 0.41.9 (path+file:///work/cellix)".to_string(),
                "null",
            ),
            ("cellix 0.41.9 (git+https://example.com/x#1)".into(), "null"),
            (format!("cellix 0.41.9 {crates}"), "\"=0.41.9\""),
            (format!("cellix 0.42.2 {crates}"), "null"),
            (format!("cellix 0.50.0 {crates}"), "null"),
            (format!("cellix 0.43.0-beta.1 {crates}"), "null"),
        ] {
            let dir = cargo(&name, req);
            let before = records(dir.path());
            let changed = replace(dir.path(), &dir.path().join("new"), "0.42.2");
            assert!(!changed.unwrap(), "{name}");
            assert_eq!(before, records(dir.path()), "{name}");
        }

        let dir = cargo(&format!("cellix 0.41.9 {crates}"), "null");
        let root = dir.path();
        let before = records(root);
        let busy = held(&root.join(".crates.toml")).unwrap().unwrap();
        assert!(!replace(root, &root.join("new"), "0.42.2").unwrap());
        drop(busy);
        fs::rename(root.join("bin/cellix"), root.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink("../elsewhere", root.join("bin/cellix")).unwrap();
        assert!(!replace(root, &root.join("new"), "0.42.2").unwrap());
        assert_eq!(before, records(root));

        let none = tempfile::tempdir().unwrap();
        assert!(!replace(none.path(), Path::new("/bin/sh"), "0.42.2").unwrap());
        assert_eq!(fs::read_dir(none.path()).unwrap().count(), 0);
    }

    #[test]
    fn only_the_copy_desktop_installed_brings_cargos_up() {
        let home = Path::new("/home/ws");
        let desktop = "/home/ws/.local/share/cellix/desktop/v0.42.2/x/cellix";
        assert!(from_desktop(Path::new(desktop), home));
        for other in ["/home/ws/.cargo/bin/cellix", "/usr/local/bin/cellix"] {
            assert!(!from_desktop(Path::new(other), home));
        }
    }
}
