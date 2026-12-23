//! Copying and moving regular files through the Explorer's own clipboard: the person copies a
//! file, chooses a folder, and pastes. Every file is copied whole into a hidden temporary
//! beside its target and renamed when its bytes are in place, so a failure or a cancel leaves
//! no half file and no silently replaced one: a target already there is asked about first.
//!
//! Names are kept exactly, spaces and Unicode too. A name that names more than one path, or
//! escapes the folder, is refused; the Explorer's entries never make one, but the transport
//! that fills this clipboard later will take names from elsewhere. Directories and links are
//! left for later: regular files are what this copies.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

/// What a copy or a cut holds, waiting to be pasted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub paths: Vec<PathBuf>,
    pub cut: bool,
}

/// What to do with a name already taken in the folder pasted into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Replace,
    KeepBoth,
}

/// What a paste wrote, and what it couldn't, in words for the person.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    pub wrote: Vec<PathBuf>,
    pub said: Vec<String>,
}

/// The files of `clip` whose names are already in `into`: what the paste must ask about.
pub fn conflicts(clip: &Clip, into: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for source in &clip.paths {
        let Some(name) = source.file_name().filter(|name| one_component(name)) else {
            continue;
        };
        let target = into.join(name);
        if (target.exists() || seen.contains(&target)) && !found.contains(&target) {
            found.push(target.clone());
        }
        seen.insert(target);
    }
    found
}

/// Pastes `clip`'s files into `into`, said to be there. `conflict` says what happens to a name
/// already taken; a name taken twice within the clip is kept both after the first. Every file
/// is staged first and committed after, so a read or write that fails writes none of them.
pub fn paste(clip: &Clip, into: &Path, conflict: Conflict) -> io::Result<Pasted> {
    if !into.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{} isn't a folder", into.display()),
        ));
    }
    let mut report = Pasted::default();
    let mut planned: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut taken: HashSet<PathBuf> = HashSet::new();
    for source in &clip.paths {
        let meta = match fs::symlink_metadata(source) {
            Ok(meta) => meta,
            Err(e) => {
                report.said.push(format!("{}: {e}", source.display()));
                continue;
            }
        };
        if !meta.file_type().is_file() {
            report.said.push(format!(
                "{} isn't a regular file, so it wasn't copied",
                source.display()
            ));
            continue;
        }
        let Some(name) = source.file_name().filter(|name| one_component(name)) else {
            report
                .said
                .push(format!("{} has no plain name", source.display()));
            continue;
        };
        let direct = into.join(name);
        let target = if direct.exists() && !taken.contains(&direct) && conflict == Conflict::Replace
        {
            direct
        } else {
            unique(into, name, &taken)
        };
        taken.insert(target.clone());
        planned.push((source.clone(), target));
    }

    // Stage every file, then commit: a failure here writes nothing at all.
    struct Stage {
        source: PathBuf,
        temp: PathBuf,
        target: PathBuf,
    }
    let mut stages: Vec<Stage> = Vec::new();
    let clean = |stages: &[Stage]| {
        for stage in stages {
            let _ = fs::remove_file(&stage.temp);
        }
    };
    for (source, target) in planned {
        let meta = match fs::metadata(&source) {
            Ok(meta) => meta,
            Err(e) => {
                clean(&stages);
                return Err(io::Error::new(
                    e.kind(),
                    format!("{}: {e}", source.display()),
                ));
            }
        };
        let (temp, mut to) = match temp_in(into) {
            Ok(made) => made,
            Err(e) => {
                clean(&stages);
                return Err(e);
            }
        };
        let copied = (|| -> io::Result<()> {
            let mut from = File::open(&source)?;
            io::copy(&mut from, &mut to)?;
            to.flush()?;
            to.sync_all()?;
            fs::set_permissions(&temp, meta.permissions())?;
            Ok(())
        })();
        if let Err(e) = copied {
            let _ = fs::remove_file(&temp);
            clean(&stages);
            return Err(io::Error::new(
                e.kind(),
                format!("{} wasn't copied: {e}", source.display()),
            ));
        }
        stages.push(Stage {
            source,
            temp,
            target,
        });
    }

    let mut committed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (index, stage) in stages.iter().enumerate() {
        if let Err(e) = fs::rename(&stage.temp, &stage.target) {
            let _ = fs::remove_file(&stage.temp);
            for later in &stages[index + 1..] {
                let _ = fs::remove_file(&later.temp);
            }
            report.said.push(format!(
                "{} couldn't be written: {e}",
                stage.target.display()
            ));
            report.wrote = committed.iter().map(|(_, target)| target.clone()).collect();
            return Ok(report);
        }
        committed.push((stage.source.clone(), stage.target.clone()));
    }
    report.wrote = committed.iter().map(|(_, target)| target.clone()).collect();

    if clip.cut {
        for (source, target) in committed {
            if let Err(e) = fs::remove_file(&source) {
                report.said.push(format!(
                    "Copied to {}, but {} wasn't removed: {e}",
                    target.display(),
                    source.display()
                ));
            }
        }
    }
    Ok(report)
}

/// Whether `name` is one plain path component: no separator, no `.` or `..`.
fn one_component(name: &OsStr) -> bool {
    let path = Path::new(name);
    let mut parts = path.components();
    matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
}

/// `into`'s first free hidden temporary for a paste, opened so no other paste takes it.
fn temp_in(into: &Path) -> io::Result<(PathBuf, File)> {
    for n in 0..1000 {
        let name = format!(".cellix-paste-{}-{n}", std::process::id());
        let path = into.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name for a paste's temporary"))
}

/// The first free name in `into` for `name`, numbered as a file manager numbers a copy:
/// `notes.md`, `notes 2.md`, `notes 3.md`. Names planned in the same paste count as taken.
fn unique(into: &Path, name: &OsStr, taken: &HashSet<PathBuf>) -> PathBuf {
    if !into.join(name).exists() && !taken.contains(&into.join(name)) {
        return into.join(name);
    }
    let text = name.to_string_lossy();
    let (stem, extension) = match text.rfind('.') {
        Some(at) if at > 0 => (&text[..at], &text[at..]),
        _ => (&*text, ""),
    };
    for n in 2.. {
        let candidate = into.join(format!("{stem} {n}{extension}"));
        if !candidate.exists() && !taken.contains(&candidate) {
            return candidate;
        }
    }
    unreachable!("a free name is always found")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bytes with NULs and high bytes, and a hash of them: a copy that keeps them exactly.
    fn binary() -> Vec<u8> {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        bytes.extend([0u8, 1, 2, 0, 255, 254, 0, 128, b'x', b'y']);
        for i in 0..5000u32 {
            bytes.push((i % 251) as u8);
        }
        bytes
    }

    fn digest(bytes: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        (dir, from, to)
    }

    /// A pasted file keeps its exact name — spaces and Unicode too — and its bytes, NULs and
    /// all, and the source is left where it was.
    #[test]
    fn a_pasted_file_keeps_its_name_and_every_byte() {
        let (_dir, from, to) = dirs();
        let name = "paper final 北京.pdf";
        let source = from.join(name);
        let bytes = binary();
        fs::write(&source, &bytes).unwrap();
        let clip = Clip {
            paths: vec![source.clone()],
            cut: false,
        };
        assert!(conflicts(&clip, &to).is_empty());
        let pasted = paste(&clip, &to, Conflict::KeepBoth).unwrap();
        assert_eq!(pasted.wrote, [to.join(name)], "{pasted:?}");
        let copy = fs::read(to.join(name)).unwrap();
        assert_eq!(copy.len(), bytes.len());
        assert_eq!(digest(&copy), digest(&bytes), "the same bytes");
        assert!(copy.contains(&0));
        assert!(source.exists(), "the source stays");
    }

    /// A name already taken is never written silently: Replace puts the new bytes there, and
    /// Keep Both makes the file manager's numbered copy.
    #[test]
    fn a_name_already_taken_is_replaced_or_kept_both() {
        let (_dir, from, to) = dirs();
        let source = from.join("notes.md");
        let target = to.join("notes.md");
        fs::write(&source, "new\n").unwrap();
        fs::write(&target, "old\n").unwrap();
        let clip = Clip {
            paths: vec![source.clone()],
            cut: false,
        };
        assert_eq!(conflicts(&clip, &to), vec![target.clone()]);
        let kept = paste(&clip, &to, Conflict::KeepBoth).unwrap();
        assert_eq!(kept.wrote, [to.join("notes 2.md")]);
        assert_eq!(fs::read(&target).unwrap(), b"old\n");
        assert_eq!(fs::read(to.join("notes 2.md")).unwrap(), b"new\n");
        let replaced = paste(&clip, &to, Conflict::Replace).unwrap();
        assert_eq!(replaced.wrote, vec![target.clone()]);
        assert_eq!(fs::read(&target).unwrap(), b"new\n");
    }

    /// Two files of one name from different folders are kept both, the second numbered, so the
    /// first isn't written over by the second.
    #[test]
    fn two_files_of_one_name_are_kept_both() {
        let (dir, _from, to) = dirs();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        fs::write(a.join("same.txt"), "one").unwrap();
        fs::write(b.join("same.txt"), "two").unwrap();
        let clip = Clip {
            paths: vec![a.join("same.txt"), b.join("same.txt")],
            cut: false,
        };
        let pasted = paste(&clip, &to, Conflict::Replace).unwrap();
        assert_eq!(pasted.wrote, [to.join("same.txt"), to.join("same 2.txt")]);
        assert_eq!(fs::read(to.join("same.txt")).unwrap(), b"one");
        assert_eq!(fs::read(to.join("same 2.txt")).unwrap(), b"two");
    }

    /// A paste that can't write leaves no target and no temporary behind.
    #[test]
    #[cfg(unix)]
    fn a_failed_paste_leaves_no_file_behind() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, from, to) = dirs();
        let source = from.join("data.bin");
        fs::write(&source, binary()).unwrap();
        fs::set_permissions(&to, fs::Permissions::from_mode(0o555)).unwrap();
        let clip = Clip {
            paths: vec![source.clone()],
            cut: false,
        };
        let result = paste(&clip, &to, Conflict::KeepBoth);
        fs::set_permissions(&to, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err(), "{result:?}");
        assert!(!to.join("data.bin").exists(), "no half file");
        let leftovers: Vec<_> = fs::read_dir(&to)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name())
            .collect();
        assert!(leftovers.is_empty(), "no temporary: {leftovers:?}");
        assert!(source.exists());
    }

    /// A cut removes its source only once the copy is written; a cut that can't write keeps the
    /// source and writes nothing.
    #[test]
    #[cfg(unix)]
    fn a_cut_removes_the_source_only_after_the_copy_is_in_place() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, from, to) = dirs();
        let source = from.join("move me.txt");
        fs::write(&source, "bytes\n").unwrap();
        let clip = Clip {
            paths: vec![source.clone()],
            cut: true,
        };
        fs::set_permissions(&to, fs::Permissions::from_mode(0o555)).unwrap();
        assert!(paste(&clip, &to, Conflict::KeepBoth).is_err());
        fs::set_permissions(&to, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(source.exists(), "a failed cut keeps its source");
        let pasted = paste(&clip, &to, Conflict::KeepBoth).unwrap();
        assert_eq!(pasted.wrote, [to.join("move me.txt")]);
        assert!(!source.exists(), "a cut takes its source");
        assert_eq!(fs::read(to.join("move me.txt")).unwrap(), b"bytes\n");
    }

    /// A folder is said to be out of this paste's scope, and nothing else is written.
    #[test]
    fn a_folder_is_not_copied_yet() {
        let (_dir, from, to) = dirs();
        let folder = from.join("papers");
        fs::create_dir(&folder).unwrap();
        let file = from.join("kept.txt");
        fs::write(&file, "kept").unwrap();
        let clip = Clip {
            paths: vec![folder.clone(), file.clone()],
            cut: false,
        };
        let pasted = paste(&clip, &to, Conflict::KeepBoth).unwrap();
        assert_eq!(pasted.wrote, [to.join("kept.txt")]);
        assert!(
            pasted
                .said
                .iter()
                .any(|said| said.contains("isn't a regular file")),
            "{pasted:?}"
        );
    }
}
