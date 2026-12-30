//! An inline review comes from a write Cellix actually made. A tool's
//! description of a change is useful to read, never authority to undo it.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 128 * 1024;
const MAX_ROWS: usize = 12;
pub(crate) const MAX_EDITS: usize = 16;

#[derive(Debug)]
pub(crate) struct Edit {
    /// A position in the last sixteen edits is reused as old edits leave.
    pub id: u64,
    pub entry: usize,
    pub path: PathBuf,
    pub relative: PathBuf,
    before: Option<String>,
    after: String,
    pub preview: Vec<(char, String)>,
    pub decision: Option<&'static str>,
}

fn checked_path(root: &Path, path: &Path) -> Option<PathBuf> {
    let parent = dunce::canonicalize(path.parent()?).ok()?;
    if !parent.starts_with(root) {
        return None;
    }
    Some(parent.join(path.file_name()?))
}

impl Edit {
    pub fn prepare(root: &Path, path: &Path, after: &str, entry: usize) -> Option<Self> {
        if after.len() > MAX_BYTES {
            return None;
        }
        let root = dunce::canonicalize(root).ok()?;
        let path = checked_path(&root, path)?;
        let relative = path.strip_prefix(root).ok()?.to_owned();
        let before = match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() && m.len() <= MAX_BYTES as u64 => {
                Some(fs::read_to_string(&path).ok()?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            _ => return None,
        };
        if before.as_deref() == Some(after) {
            return None;
        }
        let preview = preview(before.as_deref().unwrap_or_default(), after);
        static EDITS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Some(Self {
            id: EDITS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            entry,
            path,
            relative,
            before,
            after: after.to_owned(),
            preview,
            decision: None,
        })
    }

    pub fn discard(&self, root: &Path) -> io::Result<()> {
        if checked_path(&dunce::canonicalize(root)?, &self.path).as_ref() != Some(&self.path) {
            return Err(io::Error::other("The file is no longer in this workspace"));
        }
        let metadata = fs::symlink_metadata(&self.path)?;
        if !metadata.is_file()
            || metadata.len() != self.after.len() as u64
            || fs::read(&self.path)? != self.after.as_bytes()
        {
            return Err(io::Error::other(
                "The file changed again. Review its latest changes first",
            ));
        }
        if let Some(before) = &self.before {
            let mut out = tempfile::NamedTempFile::new_in(self.path.parent().unwrap())?;
            out.write_all(before.as_bytes())?;
            out.as_file().set_permissions(metadata.permissions())?;
            out.persist(&self.path)?;
        } else {
            // Keep a recoverable copy of a newly created file. A private
            // directory gives each discard its own name, even for retries.
            let folder = root.join(".cellix");
            fs::create_dir_all(&folder)?;
            if dunce::canonicalize(&folder)? != dunce::canonicalize(root)?.join(".cellix") {
                return Err(io::Error::other("Cannot keep a copy in this workspace"));
            }
            let backup = tempfile::Builder::new()
                .prefix("discarded-")
                .tempdir_in(folder)?;
            fs::rename(
                &self.path,
                backup.path().join(self.path.file_name().unwrap()),
            )?;
            let _ = backup.keep();
        }
        Ok(())
    }
}

/// Compute this once, when writing. Keep drawing proportional to the small
/// preview, even for a generated file or one very long line.
fn preview(before: &str, after: &str) -> Vec<(char, String)> {
    use cellix_review::{Row, RowKind};
    let mut result = Vec::new();
    if [before, after]
        .iter()
        .any(|s| s.lines().take(2001).count() > 2000 || s.lines().any(|l| l.len() > 2048))
    {
        return vec![(' ', "Large edit · Open the file to review".into())];
    }
    for row in cellix_review::file_diff(before, after).rows {
        if let Row::Line {
            left, right, kind, ..
        } = row
            && kind != RowKind::Same
        {
            if let Some(line) = left {
                result.push(('-', line.text));
            }
            if let Some(line) = right {
                result.push(('+', line.text));
            }
        }
        if result.len() > MAX_ROWS {
            result.truncate(MAX_ROWS);
            result.push((' ', "More changes in the file…".into()));
            break;
        }
    }
    if result.is_empty() {
        result.push((' ', "File or line ending changed".into()));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discarding_an_acp_edit_preserves_a_later_edit_and_keeps_new_files_recoverable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("new.txt");
        let edit = Edit::prepare(root, &path, "mine", 0).unwrap();
        fs::write(&path, "a later edit").unwrap();
        assert!(edit.discard(root).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "a later edit");
        fs::write(&path, "mine").unwrap();
        edit.discard(root).unwrap();
        assert!(!path.exists());
        let copy = fs::read_dir(root.join(".cellix"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read_to_string(copy.join("new.txt")).unwrap(), "mine");
    }
    #[cfg(unix)]
    #[test]
    fn discard_does_not_follow_a_replaced_file_or_folder() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join("sub");
        fs::create_dir(&folder).unwrap();
        let path = folder.join("file");
        let other = outside.path().join("file");
        fs::write(&path, "old").unwrap();
        fs::write(&other, "new").unwrap();
        let edit = Edit::prepare(root, &path, "new", 0).unwrap();
        fs::rename(&path, root.join("save")).unwrap();
        symlink(&other, &path).unwrap();
        assert!(edit.discard(root).is_err());
        fs::rename(&folder, root.join("was")).unwrap();
        symlink(outside.path(), &folder).unwrap();
        assert!(edit.discard(root).is_err());
        assert_eq!(fs::read_to_string(other).unwrap(), "new");
    }
}
