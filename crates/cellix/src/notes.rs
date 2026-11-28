//! Document Notes: one editable entry per document, kept outside the document itself as
//! `.cellix/notes/<name>-<key>.md` under the workspace. The key is a hash of the document's
//! path from the workspace, so two PDFs with the same basename in different folders keep their
//! own notes, and the entry survives restarts. Each save keeps the last good copy beside it
//! (`…​.bak`), so a note whose file is missing or unreadable can still be read back, and a
//! save that can't be made says so and leaves what was there. Nothing ever writes to the
//! document itself: its bytes are untouched.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Where a workspace's notes live, from its root.
const FOLDER: &str = ".cellix/notes";

/// The document's path as the workspace knows it, which is its identity in the notes' names.
fn identity(root: &Path, document: &Path) -> String {
    let relative = document.strip_prefix(root).unwrap_or(document);
    let mut text = String::new();
    for part in relative.components() {
        let part = part.as_os_str().to_string_lossy();
        if !text.is_empty() {
            text.push('/');
        }
        text.push_str(&part);
    }
    text
}

/// A name a person can read, and a key no other path shares: a hash of the whole path as the
/// workspace holds it, in eight hex letters.
fn stem(root: &Path, document: &Path) -> String {
    let name = document
        .file_name()
        .map_or("document", |name| name.to_str().unwrap_or("document"));
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            slug.push(c);
        } else {
            slug.push('_');
        }
    }
    // FNV-1a, 64 bits: short, stable and collision-led by the whole path.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in identity(root, document).bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{slug}-{hash:016x}")
}

/// The file a document's notes are kept in.
pub fn file(root: &Path, document: &Path) -> PathBuf {
    root.join(FOLDER).join(stem(root, document) + ".md")
}

/// The last good copy, read when the note's own file is gone or unreadable.
pub fn backup(root: &Path, document: &Path) -> PathBuf {
    file(root, document).with_extension("md.bak")
}

/// Whether a file is one of this workspace's notes' entries.
pub fn is_note(root: &Path, path: &Path) -> bool {
    path.starts_with(root.join(FOLDER))
}

/// Keeps the note as it stands, before the editor writes over it: the last good copy its own
/// tab's saves leave, as the store's saves do.
pub fn keep_copy(path: &Path) -> io::Result<()> {
    if path.exists() {
        fs::copy(path, path.with_extension("md.bak"))?;
    }
    Ok(())
}

/// The note as last saved, or empty when there is none. A note file that can't be read falls
/// back to its last good copy, so a torn or lost write costs the last edit rather than all the
/// words. `Ok((text, recovered))` says whether the copy was used.
pub fn load(root: &Path, document: &Path) -> io::Result<(String, bool)> {
    match fs::read_to_string(file(root, document)) {
        Ok(text) => Ok((text, false)),
        Err(_) => match fs::read_to_string(backup(root, document)) {
            Ok(text) => Ok((text, true)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok((String::new(), false)),
            Err(e) => Err(e),
        },
    }
}

/// Saves the note: the last good copy is kept, then the new words are written whole or not at
/// all, so a failed write leaves the previous note where it was. The document itself is only
/// read to find its name, never written.
pub fn save(root: &Path, document: &Path, text: &str) -> io::Result<()> {
    let path = file(root, document);
    let folder = match path.parent() {
        Some(folder) => folder,
        None => return Err(io::Error::other("no notes folder")),
    };
    fs::create_dir_all(folder)?;
    if path.exists() {
        fs::copy(&path, backup(root, document))?;
    }
    let fresh = path.with_extension("md.new");
    fs::write(&fresh, text)?;
    fs::rename(&fresh, &path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("papers")).unwrap();
        dir
    }

    /// A note is kept beside the document, never in it, and comes back after a restart: the
    /// document's bytes are the same before and after.
    #[test]
    fn notes_round_trip_outside_the_document_for_every_format() {
        let dir = workspace();
        let root = dir.path();
        for (name, bytes) in [
            ("paper.pdf", b"%PDF-1.7\nbinary\x00\x01".as_slice()),
            ("notes.md", b"# Notes\n\nA paragraph.\n".as_slice()),
            ("paper.tex", b"\\documentclass{article}\n".as_slice()),
        ] {
            let document = root.join("papers").join(name);
            fs::write(&document, bytes).unwrap();
            assert_eq!(load(root, &document).unwrap(), (String::new(), false));
            save(root, &document, &format!("What I think of {name}.")).unwrap();
            // A new read, as after a restart: nothing held in memory but the folder.
            assert_eq!(
                load(root, &document).unwrap(),
                (format!("What I think of {name}."), false)
            );
            assert_eq!(fs::read(&document).unwrap(), bytes, "{name} untouched");
            assert!(
                file(root, &document).starts_with(root.join(".cellix").join("notes")),
                "{:?}",
                file(root, &document)
            );
        }
    }

    /// Two PDFs with the same basename in different folders are two documents, with their own
    /// notes, and a note written for one is never read as the other's.
    #[test]
    fn same_basename_documents_keep_their_own_notes() {
        let dir = workspace();
        let root = dir.path();
        fs::create_dir_all(root.join("drafts")).unwrap();
        let one = root.join("papers").join("paper.pdf");
        let two = root.join("drafts").join("paper.pdf");
        fs::write(&one, b"%PDF-1.7 one").unwrap();
        fs::write(&two, b"%PDF-1.7 two").unwrap();
        save(root, &one, "the published one").unwrap();
        save(root, &two, "the draft").unwrap();
        assert_ne!(file(root, &one), file(root, &two));
        assert_eq!(load(root, &one).unwrap().0, "the published one");
        assert_eq!(load(root, &two).unwrap().0, "the draft");
    }

    /// Each save keeps the last good copy: a note file lost or made unreadable is read from it,
    /// and the caller is told the copy was used. A save that can't be made leaves that copy.
    #[test]
    fn a_lost_note_falls_back_to_its_last_good_copy() {
        let dir = workspace();
        let root = dir.path();
        let document = root.join("notes.md");
        fs::write(&document, "# Notes\n").unwrap();
        save(root, &document, "first").unwrap();
        save(root, &document, "second").unwrap();
        assert_eq!(load(root, &document).unwrap(), ("second".into(), false));
        fs::remove_file(file(root, &document)).unwrap();
        assert_eq!(load(root, &document).unwrap(), ("first".into(), true));
        // The words are kept where they can be read while the note is being repaired.
        assert!(backup(root, &document).exists());
        assert_eq!(fs::read(&document).unwrap(), b"# Notes\n");
    }

    /// A save that can't be written reports it and leaves the note as it was: none of this
    /// touches the document either.
    #[test]
    fn a_failed_save_says_so_and_keeps_the_last_note() {
        let dir = workspace();
        let root = dir.path();
        let document = root.join("notes.md");
        fs::write(&document, "words\n").unwrap();
        save(root, &document, "kept").unwrap();
        // Where the new words have to be written, a folder stands in the way.
        let blocked = file(root, &document).with_extension("md.new");
        fs::create_dir_all(&blocked).unwrap();
        let failed = save(root, &document, "lost");
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(load(root, &document).unwrap().0, "kept");
        assert_eq!(fs::read(&document).unwrap(), b"words\n");
    }
}
