//! The Cellix a restart starts, watched for a newer version (#116): once one is installed, as
//! by `brew upgrade`, Desktop's update or an install over the old file, every window on this
//! server offers to restart it, from the bar at its foot.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Default)]
pub(crate) struct Installed {
    /// The program to watch and restart with, where a test names one; else Cellix's own
    /// (`hold::own_program`), which is what a restart starts.
    pub(crate) program: Option<PathBuf>,
    /// Its file as the last look saw it.
    seen: Option<Stamp>,
    /// Its version, asked away from the loop.
    asking: Option<Receiver<Option<String>>>,
    /// A newer version installed than this server runs, which the bar offers to restart for.
    pub(crate) newer: Option<String>,
}

/// A file as a look sees it: another file at the path, or the same one written again.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    id: u64,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

impl Installed {
    /// The Cellix a restart starts: a test's, or the tour's (`CELLIX_INSTALLED_FOR_TEST`), else
    /// Cellix's own.
    pub(crate) fn program(&self) -> std::io::Result<PathBuf> {
        self.program
            .clone()
            .or_else(|| std::env::var_os("CELLIX_INSTALLED_FOR_TEST").map(PathBuf::from))
            .map_or_else(crate::hold::own_program, Ok)
    }

    /// Looks at that file, and asks its version only when it changed since the last look: the
    /// first look only notes it, as the program this server was started from.
    pub(crate) fn look(&mut self) {
        if self.asking.is_some() {
            return;
        }
        let Ok(program) = self.program() else {
            return;
        };
        let Some(stamp) = stamp(&program) else {
            return;
        };
        let before = self.seen.replace(stamp);
        if before.is_none() || before == Some(stamp) {
            return;
        }
        let (send, asking) = channel();
        std::thread::spawn(move || {
            let _ = send.send(version_of(&program));
            crate::wake::poke();
        });
        self.asking = Some(asking);
    }

    /// Takes the version asked, if it has come: whether what the bar offers changed.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(asking) = &self.asking else {
            return false;
        };
        let said = match asking.try_recv() {
            Ok(said) => said,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => None,
        };
        self.asking = None;
        let newer = said.filter(|version| newer_than(version, env!("CARGO_PKG_VERSION")));
        let changed = newer != self.newer;
        self.newer = newer;
        changed
    }

    /// Whether a version is still being asked.
    #[cfg(test)]
    pub(crate) fn asking(&self) -> bool {
        self.asking.is_some()
    }
}

fn stamp(program: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(program).ok()?;
    #[cfg(unix)]
    let id = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let id = 0;
    Some(Stamp {
        id,
        len: meta.len(),
        modified: meta.modified().ok(),
    })
}

/// What `program --version` says it is: `cellix 0.39.1` gives `0.39.1`.
fn version_of(program: &Path) -> Option<String> {
    let out = std::process::Command::new(program)
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let version = text.split_whitespace().nth(1)?;
    parts(version).map(|_| version.to_string())
}

/// A version's three numbers, without what follows a `-` or `+`.
fn parts(version: &str) -> Option<[u64; 3]> {
    let core = version.split(['-', '+']).next()?;
    let mut numbers = core.split('.').map(|n| n.parse::<u64>().ok());
    let found = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(found)
}

/// Whether `version` is newer than `running`.
fn newer_than(version: &str, running: &str) -> bool {
    matches!((parts(version), parts(running)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::newer_than;

    #[test]
    fn only_a_higher_version_is_newer() {
        assert!(newer_than("0.39.1", "0.39.0"));
        assert!(newer_than("0.40.0", "0.39.9"));
        assert!(newer_than("1.0.0", "0.99.99"));
        assert!(newer_than("0.39.10", "0.39.9"), "by number, not by letter");
        assert!(!newer_than("0.39.0", "0.39.0"));
        assert!(!newer_than("0.38.3", "0.39.0"));
        assert!(!newer_than("unknown", "0.39.0"));
        assert!(!newer_than("0.39", "0.38.0"));
    }
}
