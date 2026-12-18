//! The tree's folders as a window holds them (1.16): each one it opened, whole, kept in the
//! tree's order, folders first and then files, each by name as the server's listing sorts.

use std::cmp::Ordering;

use cellix_wire::state::{Entry, Folder};

/// The tree's order: folders before files, then by name, byte by byte, as the server sorts
/// a listing.
pub fn order(a: &Entry, b: &Entry) -> Ordering {
    b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name))
}

/// Whether a folder as sent can be held: names that are names, each once, in the tree's
/// order, and an identity on each folder and on no file.
pub fn check(folder: &Folder) -> Result<(), String> {
    for entry in &folder.entries {
        if entry.name.is_empty() || entry.name.contains('/') || entry.name == ".." {
            return Err(format!(
                "a name in the tree that isn't one: {:?}",
                entry.name
            ));
        }
        if entry.dir == (entry.id == 0) {
            return Err(format!("{} has the wrong kind of identity", entry.name));
        }
    }
    let sorted = (folder.entries.windows(2)).all(|w| order(&w[0], &w[1]) == Ordering::Less);
    if !sorted {
        return Err("a folder out of order, or with a name twice".into());
    }
    Ok(())
}

/// Applies changed names to a held folder: each of `removed` goes, and each of `set`
/// replaces the entry of its name or comes in its place.
pub fn entries(folder: &mut Folder, set: Vec<Entry>, removed: &[String]) -> Result<(), String> {
    for name in removed {
        let at = (folder.entries.iter().position(|e| e.name == *name))
            .ok_or_else(|| format!("{name} went, and it wasn't held"))?;
        folder.entries.remove(at);
    }
    for entry in set {
        folder.entries.retain(|e| e.name != entry.name);
        let at = (folder.entries).partition_point(|e| order(e, &entry) == Ordering::Less);
        folder.entries.insert(at, entry);
    }
    check(folder)
}
