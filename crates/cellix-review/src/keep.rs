//! Stage the exact replacement Review computed. Git compares the original
//! blob under its own index lock. A context patch can slide to another copy
//! of the block, even with a line number in its header (#270).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::diff::quoted;
use crate::git::{apply_to_index, command, git_bytes, git_on, literal, path_of, unfiltered};
use crate::{FILE_CHANGED, look};

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    mode: String,
    object: String,
}

fn entry(root: &Path, path: &Path) -> Option<Option<Entry>> {
    let bytes = git_on(root, &["ls-files", "-s", "-z", "--"], &[literal(path)])?;
    if bytes.is_empty() {
        return Some(None);
    }
    let one = bytes.strip_suffix(b"\0")?;
    let tab = one.iter().position(|byte| *byte == b'\t')?;
    if path_of(&one[tab + 1..])? != path || one.contains(&0) {
        return None;
    }
    let mut fields = std::str::from_utf8(&one[..tab]).ok()?.split(' ');
    let mode = fields.next()?;
    let object = fields.next()?;
    if !matches!(mode, "100644" | "100755") || fields.next()? != "0" || fields.next().is_some() {
        return None;
    }
    Some(Some(Entry {
        mode: mode.into(),
        object: object.into(),
    }))
}

/// What's staged of the file when its diff is read. An absent file differs
/// from an empty file both here and on disk.
#[derive(Debug, PartialEq, Eq)]
pub struct ForKeep {
    path: PathBuf,
    present: bool,
    staged: Option<Entry>,
}

impl ForKeep {
    pub fn read(root: &Path, path: &Path) -> (String, Option<Self>) {
        let (text, present) = match std::fs::read_to_string(root.join(path)) {
            Ok(text) => (text, true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
            Err(_) => return (String::new(), None),
        };
        let shown = entry(root, path).map(|staged| Self {
            path: path.into(),
            present,
            staged,
        });
        (text, shown)
    }

    pub fn presence(&self) -> (bool, bool) {
        (self.present, self.staged.is_some())
    }

    fn check(&self, root: &Path, shown: &str) -> Result<(), String> {
        let file = root.join(&self.path);
        let same = match std::fs::symlink_metadata(&file) {
            Ok(m) => {
                self.present
                    && m.is_file()
                    && std::fs::read(&file).is_ok_and(|bytes| bytes == shown.as_bytes())
            }
            Err(e) => !self.present && shown.is_empty() && e.kind() == std::io::ErrorKind::NotFound,
        };
        if !same || entry(root, &self.path).as_ref() != Some(&self.staged) {
            return Err(FILE_CHANGED.into());
        }
        Ok(())
    }

    pub fn stage(
        &mut self,
        root: &Path,
        path: &Path,
        shown: &str,
        make: impl FnOnce(&str) -> Option<String>,
    ) -> Result<(), String> {
        if path != self.path {
            return Err(FILE_CHANGED.into());
        }
        unfiltered(root, path)?;
        look::to_stage(root, &[path.to_owned()], "stage it in Source Control")?;
        self.check(root, shown)?;
        let held = match &self.staged {
            None => String::new(),
            Some(entry) => {
                let bytes =
                    git_bytes(root, &["cat-file", "blob", &entry.object]).ok_or(FILE_CHANGED)?;
                String::from_utf8(bytes).map_err(|_| FILE_CHANGED)?
            }
        };
        let text = make(&held).ok_or(FILE_CHANGED)?;
        if text == held && self.present == self.staged.is_some() {
            return Ok(());
        }
        let top = look::from_top(root, path).ok_or(FILE_CHANGED)?;
        let (a, b) = (quoted('a', &top), quoted('b', &top));
        let next = if self.present {
            let mode = match &self.staged {
                Some(entry) => entry.mode.clone(),
                None => new_mode(&root.join(path))?.into(),
            };
            let object = blob(root, &top, text.as_bytes())?;
            Some(Entry { mode, object })
        } else {
            if !text.is_empty() {
                return Err(FILE_CHANGED.into());
            }
            None
        };
        let (mode, from, to) = match (&self.staged, &next) {
            (Some(was), Some(new)) => (String::new(), was.object.clone(), new.object.clone()),
            (None, Some(new)) => (
                format!("new file mode {}\n", new.mode),
                "0".repeat(new.object.len()),
                new.object.clone(),
            ),
            (Some(was), None) => (
                format!("deleted file mode {}\n", was.mode),
                was.object.clone(),
                "0".repeat(was.object.len()),
            ),
            (None, None) => return Ok(()),
        };
        // Both objects already exist. With complete object names, git apply
        // checks the preimage and reads the replacement directly from Git.
        let patch = format!(
            "diff --git {a} {b}\n{mode}index {from}..{to}\nBinary files {a} and {b} differ\n"
        );
        self.check(root, shown)?;
        apply_to_index(root, &[], &patch)?;
        self.staged = next;
        Ok(())
    }
}

fn new_mode(_path: &Path) -> Result<&'static str, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let found = std::fs::symlink_metadata(_path).map_err(|_| FILE_CHANGED)?;
        if found.permissions().mode() & 0o100 != 0 {
            return Ok("100755");
        }
    }
    Ok("100644")
}

fn blob(root: &Path, top: &Path, bytes: &[u8]) -> Result<String, String> {
    let hash = |literal: bool, write: bool| -> Result<String, String> {
        let mut git = command(root);
        git.args(["hash-object", "--stdin"]);
        if write {
            git.arg("-w");
        }
        if literal {
            git.arg("--no-filters");
        } else {
            let mut path = std::ffi::OsString::from("--path=");
            path.push(top);
            git.arg(path);
        }
        let mut child = git
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let sent = child.stdin.take().ok_or(FILE_CHANGED)?.write_all(bytes);
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if sent.is_err() || !out.status.success() {
            return Err(FILE_CHANGED.into());
        }
        Ok(String::from_utf8(out.stdout)
            .map_err(|_| FILE_CHANGED)?
            .trim()
            .to_owned())
    };
    if bytes.contains(&b'\r') && hash(false, false)? != hash(true, false)? {
        return Err(
            "Git changes this file's line endings. Stage the whole file in Source Control".into(),
        );
    }
    hash(true, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{git, index_text, tests::repo};
    use std::fs;

    #[test]
    fn keep_distinguishes_deletion_from_an_empty_file_at_both_ends() {
        for delete in [false, true] {
            let dir = repo();
            let root = dir.path();
            let path = Path::new("kept.txt");
            let file = root.join(path);
            if delete {
                fs::remove_file(&file).unwrap();
            } else {
                fs::write(&file, "").unwrap();
            }
            let (shown, mut snapshot) = ForKeep::read(root, path);
            let held = snapshot.as_mut().unwrap();
            if delete {
                fs::write(&file, "").unwrap();
            } else {
                fs::remove_file(&file).unwrap();
            }
            assert_eq!(
                held.stage(root, path, &shown, |_| Some(String::new()))
                    .unwrap_err(),
                FILE_CHANGED
            );
            assert_eq!(index_text(root, path), "one\n");
            if delete {
                fs::remove_file(&file).unwrap();
            } else {
                fs::write(&file, "").unwrap();
            }
            held.stage(root, path, &shown, |_| Some(String::new()))
                .unwrap();
            assert_eq!(entry(root, path).unwrap().is_none(), delete);
            assert_eq!(file.exists(), !delete);
            assert_eq!(index_text(root, path), "");
        }
    }

    #[test]
    fn keeping_a_change_in_a_subfolder_uses_its_literal_name_and_exact_bytes() {
        let dir = repo();
        git(dir.path(), &["config", "core.autocrlf", "false"]).unwrap();
        let root = dir.path().join("sub");
        fs::create_dir(&root).unwrap();
        let name = Path::new("p[1] 2026-01-02");
        for text in ["first", "second\n", "a\r\nb\r\n"] {
            fs::write(root.join(name), text).unwrap();
            let (shown, mut held) = ForKeep::read(&root, name);
            held.as_mut()
                .unwrap()
                .stage(&root, name, &shown, |_| Some(shown.clone()))
                .unwrap();
            assert_eq!(index_text(&root, name), text);
            assert_eq!(index_text(dir.path(), Path::new("kept.txt")), "one\n");
            assert_eq!(
                git(dir.path(), &["ls-files", "sub"]).unwrap().trim(),
                "sub/p[1] 2026-01-02"
            );
        }
    }

    #[test]
    fn keep_leaves_an_existing_git_lock_and_unrelated_index_entries_alone() {
        let dir = repo();
        let root = dir.path();
        let path = Path::new("kept.txt");
        fs::write(root.join(path), "two\n").unwrap();
        let (shown, mut held) = ForKeep::read(root, path);
        let lock = root.join(".git/index.lock");
        fs::write(&lock, "busy").unwrap();
        let held = held.as_mut().unwrap();
        assert!(
            held.stage(root, path, &shown, |_| Some(shown.clone()))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&lock).unwrap(), "busy");
        assert_eq!(index_text(root, path), "one\n");
        fs::remove_file(lock).unwrap();
        fs::write(root.join("gone.txt"), "also staged\n").unwrap();
        git(root, &["add", "gone.txt"]).unwrap();
        held.stage(root, path, &shown, |_| Some(shown.clone()))
            .unwrap();
        assert_eq!(index_text(root, Path::new("gone.txt")), "also staged\n");
        assert_eq!(index_text(root, path), "two\n");
    }

    #[test]
    fn keep_refuses_a_line_ending_conversion_instead_of_storing_raw_bytes() {
        let dir = repo();
        let root = dir.path();
        git(root, &["config", "core.autocrlf", "true"]).unwrap();
        let path = Path::new("kept.txt");
        fs::write(root.join(path), "two\r\n").unwrap();
        let (shown, mut held) = ForKeep::read(root, path);
        let refusal = held
            .as_mut()
            .unwrap()
            .stage(root, path, &shown, |_| Some(shown.clone()))
            .unwrap_err();
        assert!(refusal.contains("line endings"), "{refusal}");
        assert_eq!(index_text(root, path), "one\n");
        assert_eq!(fs::read(root.join(path)).unwrap(), b"two\r\n");
    }

    #[test]
    fn keep_rechecks_the_index_after_preparing_the_replacement() {
        let dir = repo();
        let root = dir.path();
        let path = Path::new("kept.txt");
        let file = root.join(path);
        fs::write(&file, "changed\n").unwrap();
        let (shown, mut held) = ForKeep::read(root, path);
        let result = held.as_mut().unwrap().stage(root, path, &shown, |_| {
            fs::write(&file, "other staging\n").unwrap();
            git(root, &["add", "kept.txt"]).unwrap();
            fs::write(&file, &shown).unwrap();
            Some(shown.clone())
        });
        assert_eq!(result.unwrap_err(), FILE_CHANGED);
        assert_eq!(index_text(root, path), "other staging\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), shown);
    }
}
