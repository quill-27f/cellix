//! Only stable, approved directories are visible to Chromium. Keep the
//! previous version until Chromium acknowledges the new one.
use super::{Candidate, DISK, Info, Result, details, fs, json_file, valid_id, version};
use std::path::{Path, PathBuf};

pub(crate) fn installed(root: &Path) -> Vec<Info> {
    let mut list = Vec::new();
    if let Ok(files) = fs::read_dir(root) {
        for entry in files.flatten() {
            let id = entry.file_name();
            if let Some(id) = id.to_str().filter(|s| valid_id(s))
                && entry.file_type().is_ok_and(|t| t.is_dir())
                && let Some(info) = read_info(root, id)
            {
                list.push(info);
            }
        }
    }
    list.sort_by_cached_key(|info| info.name.to_lowercase());
    list
}

fn read_info(root: &Path, id: &str) -> Option<Info> {
    let path = root.join(id);
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    let manifest = json_file(&path.join("manifest.json"))?;
    details(id, &manifest, &path).ok()
}

pub(crate) struct Change {
    pub id: String,
    pub path: PathBuf,
    pub release: String,
    pub remove: bool,
    previous: Option<tempfile::TempDir>,
}

impl Change {
    pub fn install(root: &Path, next: Candidate) -> Result<Self> {
        let id = next.info.id;
        let path = root.join(&id);
        if !valid_id(&id) || next.folder.path().parent() != Some(root) {
            return Err(DISK);
        }
        let previous = if path.symlink_metadata().is_ok() {
            let old = read_info(root, &id).ok_or(DISK)?;
            if version(&old.version) >= version(&next.info.version) {
                return Err("This version or a newer one is already installed.");
            }
            let backup = tempfile::Builder::new()
                .prefix(".previous-")
                .tempdir_in(root)
                .map_err(|_| DISK)?;
            fs::rename(&path, backup.path().join("extension")).map_err(|_| DISK)?;
            Some(backup)
        } else {
            None
        };
        let change = Self {
            id,
            path,
            release: next.info.version,
            remove: false,
            previous,
        };
        if fs::rename(next.folder.path(), &change.path).is_err() {
            change.restore()?;
            return Err(DISK);
        }
        Ok(change)
    }

    pub fn remove(root: &Path, id: &str) -> Result<Self> {
        if !valid_id(id) || read_info(root, id).is_none() {
            return Err(DISK);
        }
        Ok(Self {
            id: id.to_owned(),
            path: root.join(id),
            release: String::new(),
            remove: true,
            previous: None,
        })
    }

    fn restore(&self) -> Result<()> {
        if let Some(old) = &self.previous
            && fs::rename(old.path().join("extension"), &self.path).is_err()
        {
            return Err("Couldn’t restore the previous extension. Reinstall it from the store.");
        }
        Ok(())
    }

    pub fn finish(self, success: bool) -> Result<()> {
        if success == self.remove {
            fs::remove_dir_all(&self.path).map_err(|_| DISK)?;
            self.restore()?;
        }
        if !success {
            return Err(if self.remove {
                "The extension wasn’t removed."
            } else {
                "Chromium couldn’t load the extension."
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_approved_extension_updates_replace_the_installed_version_and_failed_loads_roll_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let id = "abcdefghijklmnopabcdefghijklmnop";
        let candidate = |release: &str| {
            let folder = tempfile::tempdir_in(root).unwrap();
            let manifest =
                serde_json::json!({"manifest_version":3,"name":"Fixture","version":release});
            fs::write(folder.path().join("manifest.json"), manifest.to_string()).unwrap();
            let info = details(id, &manifest, folder.path()).unwrap();
            Candidate { folder, info }
        };
        let approved = candidate("1.2");
        assert!(installed(root).is_empty());
        let change = Change::install(root, approved).unwrap();
        assert_eq!(change.id, id);
        assert_eq!(change.release, "1.2");
        change.finish(true).unwrap();
        drop(candidate("1.3"));
        assert_eq!(installed(root)[0].version, "1.2");
        assert!(Change::install(root, candidate("1.1")).is_err());
        assert!(
            Change::install(root, candidate("1.3"))
                .unwrap()
                .finish(false)
                .is_err()
        );
        assert_eq!(installed(root)[0].version, "1.2");
        Change::install(root, candidate("1.10"))
            .unwrap()
            .finish(true)
            .unwrap();
        assert_eq!(installed(root)[0].version, "1.10");
        assert!(Change::remove(root, id).unwrap().finish(false).is_err());
        assert_eq!(installed(root)[0].version, "1.10");
        Change::remove(root, id).unwrap().finish(true).unwrap();
        assert!(installed(root).is_empty());
        assert!(super::super::fetch("bogus", root).is_err());
    }
}
