//! Stable desktop releases. A worker downloads into memory, verifies the
//! archive and stages on the installation volume. Offer a restart after installation.
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/quill-27f/cellix/releases/latest";
const DOWNLOAD: &str = "https://github.com/quill-27f/cellix/releases/download";
const MIB: u64 = 1024 * 1024;
type Gate = Arc<Mutex<bool>>;

pub struct Updater {
    status: String,
    pending: Option<mpsc::Receiver<io::Result<Option<Version>>>>,
    prompt: Option<String>,
    latest: Option<Version>,
    pub(super) launch: Option<PathBuf>,
    watch: Option<Watch>,
    cancelled: Gate,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            status: "Updates take effect when you reopen Desktop.".into(),
            pending: None,
            prompt: None,
            latest: None,
            launch: (!cfg!(any(test, feature = "visual")))
                .then(std::env::current_exe)
                .and_then(Result::ok),
            watch: None,
            cancelled: Gate::default(),
        }
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn check(&mut self) {
        if self.busy() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.status = "Checking for updates…".into();
        self.cancelled = Gate::default();
        let gate = self.cancelled.clone();
        std::thread::spawn(move || {
            let _ = tx.send(run(&gate));
        });
    }

    pub fn poll(&mut self) {
        while let Some((label, version)) = self
            .watch
            .as_ref()
            .and_then(|watch| watch.events.try_recv().ok())
        {
            self.installed(label, version);
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(Some(new))) => self.installed("Cellix Desktop", new),
                Ok(Ok(None)) => {
                    self.status = format!(
                        "Cellix Desktop {} is up to date.",
                        env!("CARGO_PKG_VERSION")
                    )
                }
                Ok(Err(e)) => self.status = format!("Update unavailable. {e}"),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = "Update worker ended unexpectedly.".into()
                }
                Err(mpsc::TryRecvError::Empty) => return,
            }
            self.pending = None;
        }
    }

    pub fn cancel(&self) {
        // Only wait for a file swap already in progress, never for network IO.
        if let Ok(mut cancelled) = self.cancelled.lock() {
            *cancelled = true;
        }
    }
}

/// A package manager or a second window can replace either binary. Remember
/// the original launch paths, since current_exe can follow a renamed old copy.
struct Watch {
    events: mpsc::Receiver<(&'static str, Version)>,
    _stop: mpsc::Sender<()>,
}

fn stamp(path: &Path) -> Option<(std::time::SystemTime, u64, u64)> {
    let meta = path.metadata().ok()?;
    #[cfg(unix)]
    let file = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let file = 0;
    Some((meta.modified().ok()?, meta.len(), file))
}

fn reported_version(path: &Path, binary: &str) -> Option<Version> {
    use std::io::Seek;
    use std::process::{Command, Stdio};
    // A wrapper can leave stdout open in a descendant beyond our timeout.
    let mut output = tempfile::tempfile().ok()?;
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(output.try_clone().ok()?)
        .spawn()
        .ok()?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(25))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    output.rewind().ok()?;
    output.take(128).read_to_string(&mut text).ok()?;
    Version::parse(text.trim().strip_prefix(binary)?.strip_prefix(' ')?).ok()
}

impl Watch {
    fn start(ctx: egui::Context, desktop: PathBuf, cli: PathBuf, delay: Duration) -> Self {
        let (send, events) = mpsc::channel();
        let (stop, done) = mpsc::channel();
        let mut files = [
            ("cellix-desktop", "Cellix Desktop", stamp(&desktop), desktop),
            ("cellix", "Cellix CLI", stamp(&cli), cli),
        ];
        std::thread::spawn(move || {
            let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
            let baseline =
                reported_version(&files[1].3, "cellix").unwrap_or_else(|| current.clone());
            while let Err(mpsc::RecvTimeoutError::Timeout) = done.recv_timeout(delay) {
                for (binary, label, seen, path) in &mut files {
                    let Some(now) = stamp(path) else { continue };
                    if *seen == Some(now) {
                        continue;
                    }
                    if let Some(version) = reported_version(path, binary) {
                        *seen = Some(now);
                        if &version
                            <= if *binary == "cellix" {
                                &baseline
                            } else {
                                &current
                            }
                        {
                            continue;
                        }
                        if send.send((*label, version)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            }
        });
        Self {
            events,
            _stop: stop,
        }
    }
}

impl Updater {
    pub fn watch(&mut self, ctx: &egui::Context) {
        let Some(exe) = self.launch.clone() else {
            return;
        };
        let cli = crate::local_cli();
        let cli = if cli.is_absolute() {
            cli
        } else {
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter(|path| path.is_absolute())
                .map(|path| path.join(&cli))
                .find(|path| path.is_file())
                .unwrap_or_else(|| exe.with_file_name(cli))
        };
        self.watch = Some(Watch::start(ctx.clone(), exe, cli, Duration::from_secs(15)));
    }

    pub(super) fn installed(&mut self, label: &str, version: Version) {
        if self
            .latest
            .as_ref()
            .is_some_and(|latest| latest >= &version)
            || !version.pre.is_empty()
        {
            return;
        }
        let what = format!("{label} {version}");
        self.latest = Some(version);
        self.status = format!("{what} installed. Restart when ready.");
        self.prompt = Some(what);
    }

    pub fn prompt(&self) -> Option<&str> {
        self.prompt.as_deref()
    }

    pub fn later(&mut self) {
        self.prompt = None;
    }

    pub fn relaunch(&self) -> io::Result<()> {
        let exe = self
            .launch
            .as_ref()
            .ok_or_else(|| io::Error::other("Desktop’s location is unknown."))?;
        std::process::Command::new(exe).spawn()?;
        Ok(())
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    size: u64,
}

fn version(tag: &str) -> io::Result<Version> {
    let v = tag
        .strip_prefix('v')
        .and_then(|s| Version::parse(s).ok())
        .filter(|v| v.pre.is_empty() && v.build.is_empty());
    v.ok_or_else(|| io::Error::other("Unexpected release tag."))
}

fn archive_name(os: &str, arch: &str) -> io::Result<String> {
    let platform = match (os, arch) {
        ("macos", "aarch64" | "x86_64") => "apple-darwin.zip",
        ("windows", "x86_64") => "pc-windows-msvc.zip",
        ("linux", "aarch64" | "x86_64") => "unknown-linux-gnu.tar.gz",
        _ => return Err(io::Error::other("No desktop build for this platform.")),
    };
    Ok(format!("cellix-desktop-{arch}-{platform}"))
}

// GitHub redirects release asset downloads to its object store. Do not follow
// arbitrary URLs in API fields, downgrade HTTPS or forward credentials.
fn download(agent: &ureq::Agent, url: &str, limit: u64) -> io::Result<Vec<u8>> {
    let request = |url: &str| {
        agent
            .get(url)
            .call()
            .map_err(|_| io::Error::other("Could not reach the official GitHub release."))
    };
    let mut response = request(url)?;
    if response.status().is_redirection() && url.starts_with(DOWNLOAD) {
        let location = response
            .headers()
            .get("location")
            .and_then(|s| s.to_str().ok())
            .filter(|url| {
                url.starts_with("https://release-assets.githubusercontent.com/")
                    || url.starts_with("https://objects.githubusercontent.com/")
            })
            .ok_or_else(|| io::Error::other("Untrusted download redirect."))?;
        response = request(location)?;
    }
    if response.status().as_u16() != 200 {
        return Err(io::Error::other("Release download failed."));
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > limit {
        return Err(io::Error::other("Unexpected release size."));
    }
    Ok(bytes)
}

fn checksum(manifest: &[u8], name: &str) -> io::Result<String> {
    let text = std::str::from_utf8(manifest).map_err(io::Error::other)?;
    let mut matches = text
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, file)| *file == name);
    if let Some((hash, _)) = matches.next()
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit())
        && matches.next().is_none()
    {
        Ok(hash.to_ascii_lowercase())
    } else {
        Err(io::Error::other("Missing or ambiguous release checksum."))
    }
}

fn verify(asset: &Asset, expected: &str, bytes: &[u8]) -> io::Result<()> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if asset.size != bytes.len() as u64
        || expected != actual
        || asset.digest.as_deref() != Some(&format!("sha256:{actual}"))
    {
        return Err(io::Error::other(
            "Release checksum failed. No files replaced.",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Package {
    Mac,
    Windows,
    Linux,
}

impl Package {
    fn binaries(self) -> [&'static str; 2] {
        match self {
            Self::Mac => [
                "Cellix.app/Contents/MacOS/cellix",
                "Cellix.app/Contents/MacOS/cellix-desktop",
            ],
            Self::Windows => ["Cellix/cellix.exe", "Cellix/cellix-desktop.exe"],
            Self::Linux => ["Cellix/cellix", "Cellix/cellix-desktop"],
        }
    }

    // Only create known files under a fresh directory. Archive paths are
    // never joined directly, even if a future package includes links.
    fn extract(self, bytes: &[u8], stage: &Path) -> io::Result<()> {
        let bins = self.binaries();
        let mut files = bins.to_vec();
        if self == Self::Mac {
            files.extend([
                "Cellix.app/Contents/Info.plist",
                "Cellix.app/Contents/_CodeSignature/CodeResources",
                "Cellix.app/Contents/Resources/Cellix.icns",
                "Cellix.app/Contents/Resources/LICENSE-MIT",
                "Cellix.app/Contents/Resources/LICENSE-APACHE",
                "Cellix.app/Contents/Resources/README.md",
                "Cellix.app/Contents/Resources/DESKTOP.md",
                "Cellix.app/Contents/Resources/GUIDE.md",
            ]);
        }
        let mut remaining = 512 * MIB;
        let mut write = |name: &str, reader: &mut dyn Read| -> io::Result<()> {
            let Some(file) = files.iter().find(|f| **f == name) else {
                return Ok(());
            };
            let path = stage.join(file);
            fs::create_dir_all(path.parent().unwrap())?;
            let mut out = File::create_new(&path)?;
            let n = io::copy(&mut reader.take(remaining + 1), &mut out)?;
            if n == 0 || n > remaining {
                return Err(io::Error::other("Invalid release file size."));
            }
            remaining -= n;
            #[cfg(unix)]
            if bins.contains(file) {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(0o755))?;
            }
            out.sync_all()
        };
        match self {
            Self::Linux => {
                let reader = flate2::read::GzDecoder::new(bytes).take(513 * MIB);
                for entry in tar::Archive::new(reader).entries()? {
                    let mut entry = entry?;
                    if entry.header().entry_type().is_file() {
                        let name = entry.path()?.to_string_lossy().into_owned();
                        write(&name, &mut entry)?;
                    }
                }
            }
            _ => {
                let mut archive = zip::ZipArchive::new(Cursor::new(bytes))?;
                for i in 0..archive.len() {
                    let mut entry = archive.by_index(i)?;
                    if entry.is_file() && !entry.is_symlink() {
                        let name = entry.name().to_owned();
                        write(&name, &mut entry)?;
                    }
                }
            }
        }
        if bins.iter().any(|name| !stage.join(name).is_file()) {
            return Err(io::Error::other("Incomplete desktop archive."));
        }
        Ok(())
    }
}

fn installation(exe: &Path, package: Package) -> io::Result<PathBuf> {
    let unknown = || io::Error::other("Use a packaged copy of Cellix Desktop to update.");
    let dir = exe.parent().ok_or_else(unknown)?;
    let root = if package == Package::Mac {
        let app = dir.parent().and_then(Path::parent).ok_or_else(unknown)?;
        if !exe.ends_with("Cellix.app/Contents/MacOS/cellix-desktop")
            || !app.join("Contents/Info.plist").is_file()
        {
            return Err(unknown());
        }
        app.parent().ok_or_else(unknown)?
    } else {
        if !dir.join("LICENSE-MIT").is_file() || !dir.join("LICENSE-APACHE").is_file() {
            return Err(unknown());
        }
        dir
    };
    let bins = package.binaries();
    if exe.file_name() != Path::new(bins[1]).file_name()
        || bins.iter().any(|bin| {
            !dir.join(Path::new(bin).file_name().unwrap())
                .symlink_metadata()
                .is_ok_and(|m| m.is_file())
        })
    {
        return Err(unknown());
    }
    Ok(root.to_owned())
}

// Put the old files aside until every new one has landed. Keep the backups
// if even rollback fails. Windows can retain old in-use executables until exit.
fn replace(root: &Path, stage: tempfile::TempDir, package: Package, gate: &Gate) -> io::Result<()> {
    let cancelled = gate
        .lock()
        .map_err(|_| io::Error::other("Update interrupted."))?;
    if *cancelled {
        return Err(io::Error::other("Cancelled."));
    }
    let names = match package {
        Package::Mac => vec!["Cellix.app"],
        _ => package.binaries().to_vec(),
    };
    let mut old = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let target = root.join(Path::new(name).file_name().unwrap());
        let backup = stage.path().join(format!("old-{i}"));
        let source = stage.path().join(name);
        let result = fs::rename(&target, &backup).and_then(|_| {
            old.push((target.clone(), backup, source.clone()));
            fs::rename(&source, &target)
        });
        if let Err(e) = result {
            for (target, backup, source) in old.into_iter().rev() {
                if (target.exists() && fs::rename(&target, source).is_err())
                    || fs::rename(backup, &target).is_err()
                {
                    let saved = stage.keep();
                    return Err(io::Error::other(format!(
                        "Restore backups from {}",
                        saved.display()
                    )));
                }
            }
            return Err(e);
        }
    }
    Ok(())
}

fn ensure_enabled(gate: &Gate) -> io::Result<()> {
    if !matches!(gate.lock().as_deref(), Ok(false)) {
        return Err(io::Error::other("Cancelled."));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn homebrew() -> Option<PathBuf> {
    // Homebrew permits a custom app directory. Detect management using
    // the cask registry instead of guessing from the application path.
    ["/opt/homebrew", "/usr/local"]
        .iter()
        .map(Path::new)
        .find(|prefix| prefix.join("Caskroom/cellix-desktop/.metadata").is_dir())
        .map(|prefix| prefix.join("bin/brew"))
}

#[cfg(target_os = "macos")]
fn upgrade_cask(brew: &Path, url: &str, hash: &str, gate: &Gate) -> io::Result<()> {
    use std::process::{Command, Stdio};
    const CASK: &str = "quill-27f/tap/cellix-desktop";
    let call = |args: &[&str]| {
        let out = Command::new(brew)
            .args(args)
            .current_dir("/")
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env_remove("HOMEBREW_NO_QUARANTINE")
            .env("NONINTERACTIVE", "1")
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(io::Error::other(
                "Run brew upgrade --cask quill-27f/tap/cellix-desktop to review the error.",
            ));
        }
        Ok(out.stdout)
    };
    call(&["update", "--quiet"])?;
    let info: serde_json::Value =
        serde_json::from_slice(&call(&["info", "--cask", "--json=v2", CASK])?)?;
    let cask = &info["casks"][0];
    if cask["tap"] != "quill-27f/tap"
        || cask["token"] != "cellix-desktop"
        || cask["url"] != url
        || cask["sha256"] != hash
        || cask["installed"].is_null()
    {
        return Err(io::Error::other(
            "Homebrew does not have the matching verified release yet.",
        ));
    }
    ensure_enabled(gate)?;
    // Homebrew owns the installation and enforces the validated cask hash.
    // Never fall back to replacing a managed app directly.
    call(&["upgrade", "--cask", CASK])?;
    upgrade_formula(brew);
    Ok(())
}

/// The command-line Cellix is a Homebrew package of its own, beside the app's. Left behind, the
/// next `brew upgrade` offered the version Desktop had just updated to. Only where it's
/// installed from the same tap; one that can't be upgraded now is left for `brew upgrade`, as
/// the app itself is updated by then.
#[cfg(target_os = "macos")]
fn upgrade_formula(brew: &Path) {
    use std::process::{Command, Stdio};
    const FORMULA: &str = "quill-27f/tap/cellix";
    let call = |args: &[&str]| {
        Command::new(brew)
            .args(args)
            .current_dir("/")
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .env("NONINTERACTIVE", "1")
            .stdin(Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| out.stdout)
    };
    let info = call(&["info", "--formula", "--json=v2", FORMULA])
        .and_then(|out| serde_json::from_slice::<serde_json::Value>(&out).ok());
    let installed = info.is_some_and(|info| {
        let formula = &info["formulae"][0];
        formula["tap"] == "quill-27f/tap"
            && formula["installed"]
                .as_array()
                .is_some_and(|i| !i.is_empty())
            && formula["pinned"] != true
    });
    if installed {
        let _ = call(&["upgrade", "--formula", FORMULA]);
    }
}

fn installed_version(exe: &Path, expected: &Version) -> io::Result<bool> {
    let installed = std::process::Command::new(exe).arg("--version").output()?;
    Ok(installed.status.success()
        && String::from_utf8_lossy(&installed.stdout).trim()
            == format!("cellix-desktop {expected}"))
}

fn run(gate: &Gate) -> io::Result<Option<Version>> {
    use std::env::consts::{ARCH, OS};
    let package = match OS {
        "macos" => Package::Mac,
        "windows" => Package::Windows,
        _ => Package::Linux,
    };
    let exe = std::env::current_exe()?;
    let root = installation(&exe, package)?;
    let name = archive_name(OS, ARCH)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent("cellix-desktop-updater")
        .build()
        .into();
    let release: Release = serde_json::from_slice(&download(&agent, LATEST, MIB)?)?;
    let new = version(&release.tag_name)?;
    let current = Version::parse(env!("CARGO_PKG_VERSION")).map_err(io::Error::other)?;
    if release.draft || release.prerelease || new <= current {
        return Ok(None);
    }
    ensure_enabled(gate)?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == name && asset.size <= 256 * MIB)
        .ok_or_else(|| io::Error::other("No matching desktop package."))?;
    let base = format!("{DOWNLOAD}/v{new}");
    let url = format!("{base}/{name}");
    let hash = checksum(
        &download(&agent, &format!("{base}/checksums.txt"), MIB)?,
        &name,
    )?;
    if asset.digest.as_deref() != Some(&format!("sha256:{hash}")) {
        return Err(io::Error::other("Release checksums disagree."));
    }
    // Serialize across desktop windows. A stale running copy must not replace
    // an installation already updated by another process.
    let cache = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")
        .ok_or_else(|| io::Error::other("No update cache available."))?;
    fs::create_dir_all(cache.cache_dir())?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(cache.cache_dir().join("update.lock"))?;
    lock.try_lock()
        .map_err(|_| io::Error::other("Another window is updating."))?;
    if !installed_version(&exe, &current)? {
        return Err(io::Error::other(
            "The installed version changed. Restart Cellix Desktop.",
        ));
    }
    ensure_enabled(gate)?;
    #[cfg(target_os = "macos")]
    if let Some(brew) = homebrew() {
        upgrade_cask(&brew, &url, &hash, gate)?;
        if !installed_version(&exe, &new)? {
            return Err(io::Error::other(
                "Open the updated copy installed by Homebrew.",
            ));
        }
        return Ok(Some(new));
    }
    let bytes = download(&agent, &url, asset.size)?;
    verify(asset, &hash, &bytes)?;
    ensure_enabled(gate)?;
    let stage = tempfile::Builder::new()
        .prefix(".cellix-update-")
        .tempdir_in(&root)
        .map_err(|_| io::Error::other("Cannot write the installation folder. Update manually."))?;
    package.extract(&bytes, stage.path())?;
    #[cfg(target_os = "macos")]
    if !std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(stage.path().join("Cellix.app"))
        .status()?
        .success()
    {
        return Err(io::Error::other("macOS rejected the new app signature."));
    }
    if !installed_version(&stage.path().join(package.binaries()[1]), &new)? {
        return Err(io::Error::other(
            "The downloaded app did not report the expected version.",
        ));
    }
    replace(&root, stage, package, gate)?;
    Ok(Some(new))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn stable_tags_and_release_artifacts_only() {
        for tag in ["v2.0.0-beta", "2.0.0", "v2.0.0+build", "v1.0.0/../x"] {
            assert!(version(tag).is_err());
        }
        assert!(version("v1.10.0").unwrap() > version("v1.9.9").unwrap());
        for (os, arch, suffix) in [
            ("linux", "aarch64", "unknown-linux-gnu.tar.gz"),
            ("windows", "x86_64", "pc-windows-msvc.zip"),
            ("macos", "x86_64", "apple-darwin.zip"),
            ("macos", "aarch64", "apple-darwin.zip"),
        ] {
            assert_eq!(
                archive_name(os, arch).unwrap(),
                format!("cellix-desktop-{arch}-{suffix}")
            );
        }
        assert!(archive_name("windows", "aarch64").is_err());
    }

    #[test]
    fn manifest_digest_and_payload_must_agree() {
        let hash = format!("{:x}", Sha256::digest(b"abc"));
        let mut asset = Asset {
            name: "bundle.zip".into(),
            digest: Some(format!("sha256:{hash}")),
            size: 3,
        };
        let line = format!("{hash}  bundle.zip\n");
        let expected = checksum(line.as_bytes(), &asset.name).unwrap();
        assert!(checksum(line.repeat(2).as_bytes(), &asset.name).is_err());
        assert!(checksum(line.as_bytes(), "other.zip").is_err());
        verify(&asset, &expected, b"abc").unwrap();
        assert!(verify(&asset, &expected, b"abd").is_err());
        asset.digest = None;
        assert!(verify(&asset, &expected, b"abc").is_err());
    }

    fn zip_fixture(entries: &[&str]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"new").unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_stages_only_packaged_files_and_preserves_signed_resources() {
        for package in [Package::Windows, Package::Mac] {
            let root = tempfile::tempdir().unwrap();
            let stage = tempfile::tempdir_in(root.path()).unwrap();
            let [cli, app] = package.binaries();
            let icon = "Cellix.app/Contents/Resources/Cellix.icns";
            let guide = "Cellix.app/Contents/Resources/GUIDE.md";
            package
                .extract(
                    &zip_fixture(&[cli, app, "../outside", guide, icon]),
                    stage.path(),
                )
                .unwrap();
            assert!(!root.path().join("outside").exists());
            assert_eq!(stage.path().join(icon).exists(), package == Package::Mac);
            assert_eq!(stage.path().join(guide).exists(), package == Package::Mac);
            let empty = tempfile::tempdir().unwrap();
            assert!(package.extract(&zip_fixture(&[app]), empty.path()).is_err());
        }
    }

    #[test]
    fn linux_installs_both_files_and_preserves_siblings() {
        let root = tempfile::tempdir().unwrap();
        let package = Package::Linux;
        let stage = tempfile::tempdir_in(root.path()).unwrap();
        let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for name in package.binaries() {
            let mut header = tar::Header::new_gnu();
            header.set_size(3);
            header.set_mode(0o755);
            archive.append_data(&mut header, name, &b"new"[..]).unwrap();
        }
        let bytes = archive.into_inner().unwrap().finish().unwrap();
        package.extract(&bytes, stage.path()).unwrap();
        for name in [
            "cellix",
            "cellix-desktop",
            "other",
            "LICENSE-MIT",
            "LICENSE-APACHE",
        ] {
            fs::write(root.path().join(name), "old").unwrap();
        }
        let path = installation(&root.path().join("cellix-desktop"), package).unwrap();
        replace(&path, stage, package, &Gate::default()).unwrap();
        for name in ["cellix", "cellix-desktop"] {
            assert_eq!(fs::read(path.join(name)).unwrap(), b"new");
        }
        assert_eq!(fs::read(path.join("other")).unwrap(), b"old");
    }

    #[test]
    fn interrupted_or_cancelled_swaps_preserve_both_executables() {
        for cancelled in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let stage = tempfile::tempdir_in(root.path()).unwrap();
            let package = Package::Windows;
            let bins = package.binaries();
            package.extract(&zip_fixture(&bins), stage.path()).unwrap();
            for name in bins {
                fs::write(
                    root.path().join(Path::new(name).file_name().unwrap()),
                    b"old",
                )
                .unwrap();
            }
            let updater = Updater::new();
            if cancelled {
                updater.cancel();
            } else {
                fs::remove_file(stage.path().join(bins[1])).unwrap();
            }
            assert!(replace(root.path(), stage, package, &updater.cancelled).is_err());
            for name in bins {
                let path = root.path().join(Path::new(name).file_name().unwrap());
                assert_eq!(fs::read(path).unwrap(), b"old");
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn homebrew_only_upgrades_the_verified_official_cask() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let brew = temp.path().join("brew");
        let applied = temp.path().join("upgraded");
        fs::write(&brew,r#"#!/bin/sh
set -eu
case "$1" in
  update) exit 0 ;;
  info) echo '{"casks":[{"token":"cellix-desktop","tap":"quill-27f/tap","url":"release","sha256":"expected","installed":"0.34.0"}]}' ;;
  upgrade)
    test "$2" = "--cask"
    test "$3" = "quill-27f/tap/cellix-desktop"
    test "$HOMEBREW_NO_AUTO_UPDATE" = 1
    touch "$(dirname "$0")/upgraded" ;;
  *) exit 1 ;;
esac
"#).unwrap();
        fs::set_permissions(&brew, fs::Permissions::from_mode(0o700)).unwrap();
        let gate = Gate::default();
        assert!(upgrade_cask(&brew, "another", "expected", &gate).is_err());
        assert!(upgrade_cask(&brew, "release", "wrong", &gate).is_err());
        assert!(!applied.exists());
        upgrade_cask(&brew, "release", "expected", &gate).unwrap();
        assert!(applied.exists());
    }

    /// Desktop's update left Homebrew's command-line Cellix behind, so the next `brew upgrade`
    /// offered the same version again. Updated with the app where it's installed from the same
    /// tap and not pinned, and whatever comes of it, the app's own update stands.
    #[test]
    #[cfg_attr(not(target_os = "macos"), ignore = "Homebrew's app is macOS's")]
    fn homebrews_command_line_cellix_is_upgraded_with_the_app() {
        #[cfg(target_os = "macos")]
        homebrews_command_line_cellix_is_upgraded_with_the_app_on_macos();
    }

    #[cfg(target_os = "macos")]
    fn homebrews_command_line_cellix_is_upgraded_with_the_app_on_macos() {
        use std::os::unix::fs::PermissionsExt;
        let installed = r#"[{"version":"0.34.0"}]"#;
        for (tap, kept, pinned, ends, asked) in [
            ("quill-27f/tap", installed, false, 0, true),
            ("quill-27f/tap", installed, false, 1, true),
            ("quill-27f/tap", "[]", false, 0, false),
            ("quill-27f/tap", installed, true, 0, false),
            ("someone/tap", installed, false, 0, false),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let brew = temp.path().join("brew");
            let script = r#"#!/bin/sh
case "$1 $2" in
  "info --cask") echo '{"casks":[{"token":"cellix-desktop","tap":"quill-27f/tap","url":"release","sha256":"expected","installed":"0.34.0"}]}' ;;
  "info --formula") echo '{"formulae":[{"tap":"TAP","pinned":PINNED,"installed":KEPT}]}' ;;
  upgrade*) echo "$*" >> "$(dirname "$0")/upgraded"; [ "$2" = --cask ] || exit ENDS ;;
esac
"#
            .replace("TAP", tap)
            .replace("PINNED", &pinned.to_string())
            .replace("KEPT", kept)
            .replace("ENDS", &ends.to_string());
            fs::write(&brew, script).unwrap();
            fs::set_permissions(&brew, fs::Permissions::from_mode(0o700)).unwrap();
            upgrade_cask(&brew, "release", "expected", &Gate::default()).unwrap();
            let calls = fs::read_to_string(temp.path().join("upgraded")).unwrap();
            let mut want = "upgrade --cask quill-27f/tap/cellix-desktop\n".to_string();
            if asked {
                want += "upgrade --formula quill-27f/tap/cellix\n";
            }
            assert_eq!(calls, want, "{tap} {kept} {pinned}");
        }
    }
}

#[test]
fn an_installed_update_offers_restart_now_or_later() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut app = crate::Desktop::load(dir.path().join("desktop.json"), &ctx).unwrap();
    let (tx, rx) = mpsc::channel();
    app.updates.pending = Some(rx);
    tx.send(Ok(Some(Version::new(99, 1, 0)))).unwrap();
    app.updates.poll();
    crate::tests::frame(&mut app, &ctx, None);
    let shown = crate::tests::frame(&mut app, &ctx, None);
    for text in ["99.1.0", "Restart Now", "Later"] {
        assert!(shown.contains(text), "{text} missing: {shown}");
    }
}

#[test]
#[cfg(unix)]
fn replacing_the_bundled_cli_or_desktop_offers_the_version_that_was_installed() {
    use crate::bootstrap::tests::executable;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cli = root.join("cellix");
    let desktop = root.join("desktop");
    executable(root, "cellix", "echo cellix 0.1.0; touch \"$0.checked\"");
    executable(root, "desktop", "echo cellix-desktop 0.1.0");
    let mut updater = Updater::new();
    updater.watch = Some(Watch::start(
        egui::Context::default(),
        desktop.clone(),
        cli.clone(),
        Duration::from_millis(30),
    ));
    let until = std::time::Instant::now() + Duration::from_secs(8);
    while !root.join("cellix.checked").is_file() {
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    for (path, label, binary, version) in [
        (&cli, "Cellix CLI", "cellix", "99.1.0"),
        (&desktop, "Cellix Desktop", "cellix-desktop", "99.2.0"),
    ] {
        executable(root, "new", &format!("echo {binary} {version}"));
        fs::rename(root.join("new"), path).unwrap();
        while updater.prompt().is_none() {
            assert!(std::time::Instant::now() < until, "missing {label}");
            updater.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(updater.prompt().unwrap(), format!("{label} {version}"));
        updater.later();
    }
}
