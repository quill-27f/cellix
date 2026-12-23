//! A folder's identity that lasts across a restart (#163). Records name a folder by its
//! device and inode, as they were when it was approved, and those stay what they were: revision
//! IDs, grant generations and key files hash them. But a Mac gives a volume its device number as
//! it mounts, so after a restart the same folder has another, and every approval made before was
//! refused. Beside the records, `History::folders` maps each recorded pair to what lasts: the
//! volume's UUID, the inode and the birth time. Once a pair has its entry, the entry decides,
//! even where the device and inode read now equal the pair, as another volume can be given the
//! old number after a restart. An entry is only ever added, under the settings lock, once the
//! whole check of the record has passed, and never replaced.
//!
//! Linux keeps `st_dev` as the volume: there it lasts across a reboot for a disk's own
//! filesystems, though not always (btrfs, device-mapper, network mounts), a limit DESIGN.md
//! states.
//!
//! The rule is one for every record that names a folder by its device and inode: `identify`
//! reads a folder, `same_folder` says whether it's the one recorded, and the approval record
//! (`History::is_folder`) and Desktop's kept state (#107) both call them.

use super::{History, invalid};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub(super) enum Volume {
    /// The volume's UUID, on macOS: fixed until the volume is erased.
    Uuid(String),
    /// `st_dev`, on Linux.
    Device(u64),
}

/// What lasts of a folder across a restart: recorded once, beside its device and inode, and
/// compared whole. Its parts are this module's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lasting {
    volume: Volume,
    /// Where the volume is mounted and its filesystem's type, so a disk image made with the
    /// volume's UUID and the folder's inode and birth, mounted over a folder above it, isn't
    /// taken for it: the real volume's mount can't be mounted over while in use.
    mount: Mount,
    inode: u64,
    /// Seconds and nanoseconds since 1970, where the system gives one: none recorded matches
    /// only none read.
    birth: Option<(i64, u32)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mount {
    /// The mount point, on macOS. Empty on Linux, where the volume is `st_dev`, a number the
    /// kernel gives each mount and nobody can choose.
    on: String,
    /// The filesystem's type: its name on macOS (`apfs`), its magic number on Linux.
    kind: String,
}

/// What one open handle on a folder says of it, all from that handle, so a folder swapped
/// between two reads can't give half of each.
#[derive(Debug, Clone)]
pub(crate) struct Seen {
    pub(crate) device: u64,
    pub(crate) inode: u64,
    /// None where it wasn't read (`seen`), or the volume can't be identified, as a network
    /// volume and some external ones can't on a Mac.
    pub(crate) lasting: Option<Lasting>,
}

/// Reads `dir`, an open folder, for its device and inode only: what a workspace with no record
/// needs, which never needs its volume identified.
pub(super) fn seen(dir: &File) -> io::Result<Seen> {
    read(dir, false)
}

/// Reads `dir`, an open folder, with what lasts of it, as a record is checked or written.
pub(super) fn identified(dir: &File) -> io::Result<Seen> {
    read(dir, true)
}

fn read(dir: &File, identify: bool) -> io::Result<Seen> {
    let meta = dir.metadata()?;
    if !meta.is_dir() {
        return Err(invalid("expected a workspace directory"));
    }
    let birth = meta
        .created()
        .ok()
        .map(|at| match at.duration_since(std::time::UNIX_EPOCH) {
            Ok(after) => (after.as_secs() as i64, after.subsec_nanos()),
            Err(before) => {
                let before = before.duration();
                (-(before.as_secs() as i64), before.subsec_nanos())
            }
        });
    #[allow(unused_mut)]
    let mut seen = Seen {
        device: meta.dev(),
        inode: meta.ino(),
        lasting: identify
            .then(|| Some((volume(dir, &meta)?, mount(dir)?)))
            .flatten()
            .map(|(volume, mount)| Lasting {
                volume,
                mount,
                inode: meta.ino(),
                birth,
            }),
    };
    #[cfg(test)]
    tests::RESTARTED.with(|after| {
        if let Some(after) = after.borrow().as_ref() {
            after(&mut seen);
        }
    });
    Ok(seen)
}

/// Where `dir`'s volume is mounted, and its filesystem's type, from the same handle.
#[cfg(target_os = "macos")]
fn mount(dir: &File) -> Option<Mount> {
    use std::os::fd::AsRawFd;
    // SAFETY: statfs is plain data; fstatfs fills it for an open descriptor.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(dir.as_raw_fd(), &mut fs) } != 0 {
        return None;
    }
    let text = |chars: &[libc::c_char]| {
        let bytes: Vec<u8> = chars
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect();
        String::from_utf8(bytes).ok().filter(|t| !t.is_empty())
    };
    Some(Mount {
        on: text(&fs.f_mntonname)?,
        kind: text(&fs.f_fstypename)?,
    })
}

#[cfg(not(target_os = "macos"))]
fn mount(dir: &File) -> Option<Mount> {
    use std::os::fd::AsRawFd;
    // SAFETY: statfs is plain data; fstatfs fills it for an open descriptor.
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(dir.as_raw_fd(), &mut fs) } != 0 {
        return None;
    }
    Some(Mount {
        on: String::new(),
        kind: format!("{:x}", fs.f_type),
    })
}

/// The volume's UUID, or None where it gives none or it can't be read.
#[cfg(target_os = "macos")]
fn volume(dir: &File, _meta: &std::fs::Metadata) -> Option<Volume> {
    use std::os::fd::AsRawFd;
    #[repr(C, packed(4))]
    struct Reply {
        length: u32,
        uuid: [u8; 16],
    }
    // SAFETY: attrlist is plain data, all zeroes a valid empty request.
    let mut asked: libc::attrlist = unsafe { std::mem::zeroed() };
    asked.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    asked.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_UUID;
    let mut reply = Reply {
        length: 0,
        uuid: [0; 16],
    };
    // SAFETY: both buffers are owned here and sized as given; the descriptor is open.
    let read = unsafe {
        libc::fgetattrlist(
            dir.as_raw_fd(),
            (&mut asked as *mut libc::attrlist).cast(),
            (&mut reply as *mut Reply).cast(),
            std::mem::size_of::<Reply>(),
            0,
        )
    };
    let (length, uuid) = (reply.length, reply.uuid);
    if read != 0 || length as usize != std::mem::size_of::<Reply>() || uuid == [0; 16] {
        return None;
    }
    Some(Volume::Uuid(
        uuid.iter().map(|b| format!("{b:02x}")).collect(),
    ))
}

#[cfg(not(target_os = "macos"))]
fn volume(_dir: &File, meta: &std::fs::Metadata) -> Option<Volume> {
    Some(Volume::Device(meta.dev()))
}

/// The most entries a record keeps. Past it, a folder is checked by its device and inode, as
/// before #163: the writer stops there, and a record with more is refused.
pub(super) const MOST: usize = 2048;

fn key(device: u64, inode: u64) -> String {
    format!("{device}:{inode}")
}

/// Why a folder read now isn't the one recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mismatch {
    /// The same path and inode on another device, with no lasting identity recorded to tell
    /// whether it's the same folder: what a restart does on a Mac to a record from before.
    DiskIdentity,
    /// Another folder: replaced, or another volume's.
    Replaced,
    /// A folder whose lasting identity was recorded, on a volume that can't be identified now.
    Unidentified,
}

impl Mismatch {
    /// Its words, for `what` ("approval record", "the selected session checkout"…).
    pub(crate) fn error(&self, what: &str, way_out: &str) -> io::Error {
        invalid(match self {
            Self::DiskIdentity => format!(
                "{what}: the folder's disk ID changed since it was approved, which a Mac \
                 restart can do, so Cellix can't tell it's the same folder: {way_out}"
            ),
            Self::Replaced => format!(
                "{what}: the folder isn't the one you approved; it was replaced, or it's on \
                 another disk: {way_out}"
            ),
            Self::Unidentified => format!(
                "{what}: the folder's disk can't be identified now, though it could be when it \
                 was approved, so Cellix can't tell it's the same folder: {way_out}"
            ),
        })
    }
}

impl Lasting {
    /// Whether it's one this module could have read: what a record read from a file is checked
    /// with before it's trusted.
    pub(crate) fn well_formed(&self) -> bool {
        (match &self.volume {
            Volume::Uuid(uuid) => uuid.len() == 32 && uuid.bytes().all(|b| b.is_ascii_hexdigit()),
            Volume::Device(_) => true,
        }) && self.birth.is_none_or(|(_, nanos)| nanos < 1_000_000_000)
            && self.mount.on.len() < 1024
            && (1..16).contains(&self.mount.kind.len())
            && !self.mount.on.contains('\0')
            && !self.mount.kind.contains('\0')
    }
}

/// Reads the folder at `path`, opened once and not through a link at its last part, with what
/// lasts of it, all from that one handle.
pub(crate) fn identify(path: &std::path::Path) -> io::Result<Seen> {
    open(path).map(|(_, seen)| seen)
}

/// Whether `seen` is the folder recorded as `pair`, with `recorded`, what lasts of it, where
/// that was recorded. Where it was, it decides, even where the pair read now is the same, as
/// another volume can be given the old number after a restart. Where it wasn't, the pair
/// decides, as before #163: the same inode on another device can't be told from another
/// folder, and is refused as `DiskIdentity`, not taken.
pub(crate) fn same_folder(
    (device, inode): (u64, u64),
    recorded: Option<&Lasting>,
    seen: &Seen,
) -> Result<(), Mismatch> {
    match recorded {
        Some(lasting) => match &seen.lasting {
            Some(now) if now == lasting => Ok(()),
            Some(_) => Err(Mismatch::Replaced),
            None => Err(Mismatch::Unidentified),
        },
        None if (seen.device, seen.inode) == (device, inode) => Ok(()),
        None if seen.inode == inode => Err(Mismatch::DiskIdentity),
        None => Err(Mismatch::Replaced),
    }
}

impl History {
    /// Whether `seen` is the folder recorded as `device` and `inode`, by its entry where it has
    /// one (`same_folder`).
    pub(super) fn is_folder(&self, pair: (u64, u64), seen: &Seen) -> Result<(), Mismatch> {
        same_folder(pair, self.folders.get(&key(pair.0, pair.1)), seen)
    }

    /// Records what lasts of the folder recorded as `device` and `inode`, read as `seen`, where
    /// the pair has no entry yet and `seen` is that pair now. Only under the settings lock, once
    /// the record's whole check has passed. Says whether it added one.
    pub(super) fn record_folder(&mut self, (device, inode): (u64, u64), seen: &Seen) -> bool {
        let Some(lasting) = &seen.lasting else {
            return false;
        };
        if self.folders.len() >= MOST {
            return false;
        }
        if (seen.device, seen.inode) != (device, inode) {
            return false;
        }
        let key = key(device, inode);
        if self.folders.contains_key(&key) {
            return false;
        }
        self.folders.insert(key, lasting.clone());
        true
    }

    /// Whether two recorded pairs may be one folder: by their entries where both have one;
    /// where either has none and the inodes agree, it can't be told, and they're taken as one,
    /// so a conflict between them is found rather than missed.
    pub(super) fn may_be_one_folder(&self, a: (u64, u64), b: (u64, u64)) -> bool {
        if a == b {
            return true;
        }
        match (
            self.folders.get(&key(a.0, a.1)),
            self.folders.get(&key(b.0, b.1)),
        ) {
            (Some(x), Some(y)) => x == y,
            _ => a.1 == b.1,
        }
    }

    /// Whether each entry is named by a device and inode, and there are no more than a record
    /// can name.
    pub(super) fn folders_well_formed(&self) -> bool {
        self.folders.len() <= MOST
            && self.folders.iter().all(|(key, lasting)| {
                key.split_once(':').is_some_and(|(device, inode)| {
                    device.parse::<u64>().is_ok() && inode.parse::<u64>() == Ok(lasting.inode)
                }) && lasting.well_formed()
            })
    }

    pub(super) fn has_folder(&self, (device, inode): (u64, u64)) -> bool {
        self.folders.contains_key(&key(device, inode))
    }

    /// Whether the workspace's own pair has its lasting identity recorded.
    pub(super) fn workspace_recorded(&self) -> bool {
        self.folders
            .contains_key(&key(self.workspace.device, self.workspace.inode))
    }
}

/// Opens `path` as a folder, not following a link there, and reads it with what lasts.
fn open(path: &std::path::Path) -> io::Result<(File, Seen)> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let seen = identified(&dir)?;
    Ok((dir, seen))
}

/// Stand-ins for a restart, a replaced folder and a volume that can't be identified, for any
/// test in the crate that records a folder: each changes what this thread's reads see.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    type After = Box<dyn Fn(&mut Seen)>;
    thread_local! {
        /// What a restart, or a replaced folder, makes of what a read sees, in this thread.
        pub(crate) static RESTARTED: RefCell<Option<After>> =
            RefCell::new(None);
    }

    /// Reads as after a Mac's restart: every device number moved by `by`, what lasts as it was.
    pub(crate) fn restart(by: u64) {
        RESTARTED.with(|after| {
            *after.borrow_mut() = Some(Box::new(move |seen: &mut Seen| {
                seen.device = seen.device.wrapping_add(by);
            }))
        });
    }

    /// Reads with `change` made to what lasts, as of another folder or volume, after `by`.
    pub(crate) fn restart_into(by: u64, change: fn(&mut Lasting)) {
        RESTARTED.with(|after| {
            *after.borrow_mut() = Some(Box::new(move |seen: &mut Seen| {
                seen.device = seen.device.wrapping_add(by);
                if let Some(lasting) = &mut seen.lasting {
                    change(lasting);
                }
            }))
        });
    }

    /// Reads as on a volume that can't be identified, as a network one, after `by`.
    pub(crate) fn unidentified(by: u64) {
        RESTARTED.with(|after| {
            *after.borrow_mut() = Some(Box::new(move |seen: &mut Seen| {
                seen.device = seen.device.wrapping_add(by);
                seen.lasting = None;
            }))
        });
    }

    pub(crate) fn no_restart() {
        RESTARTED.with(|after| *after.borrow_mut() = None);
    }

    pub(crate) fn other_volume(lasting: &mut Lasting) {
        lasting.volume = Volume::Uuid("00000000000000000000000000000001".into());
    }

    pub(crate) fn other_mount(lasting: &mut Lasting) {
        lasting.mount.on = "/Users/someone/dev".into();
    }

    pub(crate) fn other_birth(lasting: &mut Lasting) {
        lasting.birth = Some((1, 0));
    }

    use super::super::{History, record_file, set_aside};
    use std::path::{Path, PathBuf};

    /// A workspace with an approved harness, under a home of its own.
    pub(in crate::harness_revisions) fn approved() -> (tempfile::TempDir, tempfile::TempDir, PathBuf)
    {
        no_restart();
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("shop");
        std::fs::create_dir(&root).unwrap();
        let proposal = crate::harness::preview(
            "Keep prices right",
            &["engineering"],
            &["Prices match finance's export"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::save(&root, &proposal).unwrap();
        let history = History::read(&root).unwrap();
        crate::harness_setup::activate(&root, &history, proposal).unwrap();
        (home, dir, root)
    }

    fn record_path(root: &Path) -> PathBuf {
        record_file(&super::super::Workspace::open(root).unwrap(), false).unwrap()
    }

    fn record_json(root: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(record_path(root)).unwrap()).unwrap()
    }

    /// Makes the record one written before #163: no lasting identities, schema 13.
    fn from_before(root: &Path) -> serde_json::Value {
        let mut record = record_json(root);
        record.as_object_mut().unwrap().remove("folders");
        record["schema_version"] = 13.into();
        std::fs::write(record_path(root), serde_json::to_vec(&record).unwrap()).unwrap();
        record
    }

    /// The approval a person gave before a restart is still theirs after it, on a Mac where
    /// the restart gave the folder's volume another device number: its revisions read as they
    /// were made, and a new one is approved on top.
    #[test]
    fn an_approval_lasts_across_a_restart_that_changes_the_device() {
        let (_home, _dir, root) = approved();
        let before = History::read(&root).unwrap();
        assert!(before.workspace_recorded());
        restart(7);
        let after = History::read(&root).expect("the same folder after a restart");
        let ids = |h: &History| h.revisions.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&after), ids(&before));
        assert_eq!(after.workspace, before.workspace);
        // Updates take it too, and the device recorded stays what the revisions were made with.
        crate::harness_revisions::problems::report(&root, "lead", None, "a report").unwrap();
        assert_eq!(History::read(&root).unwrap().workspace, before.workspace);
        no_restart();
    }

    /// A record from before #163 gains what lasts of its folder when next read, once, and
    /// nothing else of it changes: revision IDs, hashed from the device and inode, still hold.
    #[test]
    fn a_record_from_before_gains_what_lasts_once_and_nothing_else() {
        let (_home, _dir, root) = approved();
        let old = from_before(&root);
        let read = History::read(&root).unwrap();
        let mut now = record_json(&root);
        let folders = now
            .as_object_mut()
            .unwrap()
            .remove("folders")
            .expect("added");
        assert_eq!(folders.as_object().unwrap().len(), 1, "{folders}");
        assert_eq!(now["schema_version"], 14);
        now["schema_version"] = 13.into();
        assert_eq!(now, old, "only the identity was added");
        let ids = |h: &History| h.revisions.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&History::read(&root).unwrap()), ids(&read));
        let bytes = std::fs::read(record_path(&root)).unwrap();
        History::read(&root).unwrap();
        assert_eq!(
            std::fs::read(record_path(&root)).unwrap(),
            bytes,
            "added once"
        );
    }

    /// A record from before #163 read after a restart can't be told to be this folder's, so
    /// it's refused, with what happened and the way out; set aside, the harness is approved
    /// again as a new one.
    #[test]
    fn a_record_from_before_a_restart_is_refused_with_the_way_out() {
        let (_home, _dir, root) = approved();
        from_before(&root);
        restart(7);
        let refused = History::read(&root).unwrap_err().to_string();
        assert!(refused.contains("disk ID changed"), "{refused}");
        assert!(refused.contains("cellix harness set-aside"), "{refused}");
        assert!(refused.contains("approve the harness again"), "{refused}");
        let records = record_path(&root).parent().unwrap().to_owned();
        let kept = set_aside(&root).unwrap();
        assert!(
            kept.starts_with(records.join("removed")),
            "{}",
            kept.display()
        );
        let history = History::read(&root).unwrap();
        assert!(history.revisions.is_empty(), "nothing of it is trusted");
        let proposal = crate::harness::read_file(&crate::harness::path(&root)).unwrap();
        crate::harness_setup::activate(&root, &history, proposal).unwrap();
        assert_eq!(History::read(&root).unwrap().revisions.len(), 1);
        // A second set aside in the same millisecond keeps both.
        from_before(&root);
        restart(9);
        let again = set_aside(&root).unwrap();
        assert_ne!(again, kept);
        assert!(kept.exists() && again.exists());
        no_restart();
    }

    /// Setting aside a record that matches its folder is refused: there's nothing to set aside,
    /// and removing an approval has its own way.
    #[test]
    fn a_record_that_matches_isnt_set_aside() {
        let (_home, _dir, root) = approved();
        let refused = set_aside(&root).unwrap_err().to_string();
        assert!(refused.contains("nothing needs setting aside"), "{refused}");
        assert!(!History::read(&root).unwrap().revisions.is_empty());
    }

    /// Once recorded, what lasts decides, also where the device and inode read now are the
    /// ones recorded, as another volume can be given the old number after a restart: another
    /// volume, another mount point (an image mounted over a folder above it), another birth,
    /// or a birth where none was recorded or none where one was, is another folder.
    #[test]
    fn what_lasts_decides_even_where_the_device_and_inode_are_the_same() {
        let (_home, _dir, root) = approved();
        for (by, change) in [
            (0, other_volume as fn(&mut Lasting)),
            (0, other_birth),
            (0, other_mount),
            (7, other_mount),
            (7, other_volume),
            (7, other_birth),
        ] {
            restart_into(by, change);
            let refused = History::read(&root).unwrap_err().to_string();
            assert!(
                refused.contains("isn't the one you approved"),
                "{by}: {refused}"
            );
        }
        // A birth none recorded matches only none read, whatever this system gives.
        no_restart();
        let mut history = History::read(&root).unwrap();
        let pair = (history.workspace.device, history.workspace.inode);
        let (_, mut seen) = open(&root).unwrap();
        let mut births = |recorded, read| {
            history.folders.get_mut(&key(pair.0, pair.1)).unwrap().birth = recorded;
            seen.lasting.as_mut().unwrap().birth = read;
            history.is_folder(pair, &seen)
        };
        assert_eq!(births(None, Some((5, 0))), Err(Mismatch::Replaced));
        assert_eq!(births(Some((5, 0)), None), Err(Mismatch::Replaced));
        assert_eq!(births(Some((5, 0)), Some((5, 1))), Err(Mismatch::Replaced));
        assert_eq!(births(None, None), Ok(()));
        assert_eq!(births(Some((5, 0)), Some((5, 0))), Ok(()));
    }

    /// On a volume that can't be identified, as a network volume, a workspace with no record
    /// is approved as before, and nothing lasting is recorded; its record is then checked by
    /// device and inode as before #163, so a restart that changes the device refuses it, with
    /// set-aside the way out. A record whose folder's identity was recorded is refused where
    /// the volume can't be identified now.
    #[test]
    fn on_a_volume_that_cant_be_identified_the_check_is_todays() {
        unidentified(0);
        let (_home, _dir, root) = {
            // `approved` clears the stand-in; set it again before the approval.
            let home = tempfile::tempdir().unwrap();
            let home_path = dunce::canonicalize(home.path()).unwrap();
            crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
            let dir = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(dir.path()).unwrap().join("shop");
            std::fs::create_dir(&root).unwrap();
            let proposal = crate::harness::preview(
                "Keep prices right",
                &["engineering"],
                &["Prices match finance's export"],
                Some("claude"),
            )
            .unwrap();
            crate::harness::save(&root, &proposal).unwrap();
            let history = History::read(&root).unwrap();
            assert!(history.revisions.is_empty());
            crate::harness_setup::activate(&root, &history, proposal).unwrap();
            (home, dir, root)
        };
        let history = History::read(&root).unwrap();
        assert_eq!(history.revisions.len(), 1);
        assert!(history.folders.is_empty(), "nothing lasting to record");
        assert!(record_json(&root).get("folders").is_none());
        crate::harness_revisions::problems::report(&root, "lead", None, "a report").unwrap();
        assert!(History::read(&root).unwrap().folders.is_empty());
        unidentified(7);
        let refused = History::read(&root).unwrap_err().to_string();
        assert!(refused.contains("disk ID changed"), "{refused}");
        assert!(refused.contains("cellix harness set-aside"), "{refused}");

        // Recorded where it could be identified, then not: refused.
        no_restart();
        // The read that can identify it records it, and the next has it.
        assert!(!History::read(&root).unwrap().workspace_recorded());
        let history = History::read(&root).unwrap();
        assert!(history.workspace_recorded());
        unidentified(0);
        let refused = History::read(&root).unwrap_err().to_string();
        assert!(
            refused.contains("disk can't be identified now"),
            "{refused}"
        );
        assert!(refused.contains("cellix harness set-aside"), "{refused}");
        // Checkouts compared with each other, with nothing recorded of one, can't be told
        // apart by their inode, and are taken as one.
        let mut history = history;
        let pair = (history.workspace.device, history.workspace.inode);
        assert!(history.may_be_one_folder(pair, (pair.0 + 7, pair.1)));
        history.folders.clear();
        assert!(history.may_be_one_folder(pair, (pair.0 + 7, pair.1)));
        no_restart();
    }

    /// A folder replaced at the same path is refused, after a restart as before one.
    #[test]
    fn a_replaced_folder_is_refused() {
        let (_home, dir, root) = approved();
        std::fs::rename(&root, dir.path().join("old")).unwrap();
        std::fs::create_dir(&root).unwrap();
        for by in [0, 7] {
            restart(by);
            let refused = History::read(&root).unwrap_err().to_string();
            assert!(
                refused.contains("isn't the one you approved"),
                "{by}: {refused}"
            );
        }
        no_restart();
    }

    /// An entry is only added, never replaced, and only for the folder its pair is now.
    #[test]
    fn an_entry_is_only_added() {
        let (_home, _dir, root) = approved();
        let mut history = History::read(&root).unwrap();
        let pair = (history.workspace.device, history.workspace.inode);
        let recorded = history.folders.clone();
        let (_, mut seen) = open(&root).unwrap();
        seen.lasting.as_mut().unwrap().birth = Some((1, 0));
        assert!(!history.record_folder(pair, &seen));
        assert_eq!(history.folders, recorded);
        let mut moved = seen.clone();
        moved.device += 7;
        assert!(!history.record_folder((pair.0 + 7, pair.1), &seen));
        assert!(!history.record_folder((pair.0 + 8, pair.1), &moved));
        assert_eq!(history.folders, recorded);
    }

    /// A record keeps no more entries than it can be read with: past them, a folder is checked
    /// by its device and inode, as before #163.
    #[test]
    fn a_record_keeps_no_more_entries_than_it_reads() {
        let (_home, _dir, root) = approved();
        let mut history = History::read(&root).unwrap();
        let pair = (history.workspace.device, history.workspace.inode);
        history.folders.clear();
        let lasting = Lasting {
            volume: Volume::Uuid("a".repeat(32)),
            mount: Mount {
                on: "/".into(),
                kind: "apfs".into(),
            },
            inode: 1,
            birth: None,
        };
        for n in 0..MOST as u64 {
            history
                .folders
                .insert(key(n + 1_000_000, 1), lasting.clone());
        }
        assert!(history.folders_well_formed());
        let (_, seen) = open(&root).unwrap();
        assert!(!history.record_folder(pair, &seen));
        assert!(!history.record_folders(&Default::default()));
        assert_eq!(history.folders.len(), MOST);
        assert!(history.folders_well_formed());
    }

    /// Kept aside twice in one millisecond, both are kept.
    #[test]
    fn two_kept_aside_in_one_millisecond_are_both_kept() {
        let (_home, _dir, root) = approved();
        let history = History::read(&root).unwrap();
        let records = record_path(&root).parent().unwrap().to_owned();
        let stand_in = records.join("stand-in.json");
        let at = 1_797_000_000_000;
        let mut kept = vec![];
        for _ in 0..3 {
            std::fs::write(&stand_in, b"{}").unwrap();
            kept.push(super::super::keep_aside_at(&stand_in, "test", &history, at).unwrap());
        }
        let names: Vec<_> = kept
            .iter()
            .map(|k| k.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "stand-in-1797000000000.json",
                "stand-in-1797000000000-1.json",
                "stand-in-1797000000000-2.json"
            ]
        );
        assert!(!stand_in.exists());
    }

    /// A grant issued before a restart, retried after it with its scope prepared again, which
    /// now has the checkout's new device, is the same grant: its file is adopted as it was.
    #[test]
    fn a_grant_retried_after_a_restart_is_the_same_grant() {
        use super::super::external::{Role, issue, prepare};
        let (_home, _dir, root) = approved();
        let scope = || {
            prepare(
                &root,
                "helper",
                "helper",
                "codex",
                Role::Worker,
                vec![],
                &root,
            )
            .unwrap()
        };
        let first = scope();
        let key = issue(&root, first.clone()).unwrap();
        restart(7);
        let again = scope();
        assert_ne!(again, first, "prepared with the device now");
        assert_eq!(issue(&root, again).unwrap(), key);
        // Another volume's folder at the path isn't: the record itself is refused there.
        restart_into(7, other_volume);
        let refused = issue(&root, first).unwrap_err().to_string();
        assert!(refused.contains("isn't the one you approved"), "{refused}");
        no_restart();
    }

    /// Two recorded checkouts are one folder where their entries agree; where either has none
    /// and their inodes agree, it can't be told, and they're taken as one, so an owner's
    /// conflict is found rather than missed.
    #[test]
    fn recorded_checkouts_with_no_entry_and_one_inode_are_taken_as_one() {
        let (_home, _dir, root) = approved();
        let mut history = History::read(&root).unwrap();
        history.folders.clear();
        assert!(history.may_be_one_folder((1, 5), (1, 5)));
        assert!(history.may_be_one_folder((1, 5), (2, 5)));
        assert!(!history.may_be_one_folder((1, 5), (1, 6)));
        let lasting = |volume: &str| Lasting {
            volume: Volume::Uuid(volume.repeat(32)),
            mount: Mount {
                on: "/".into(),
                kind: "apfs".into(),
            },
            inode: 5,
            birth: None,
        };
        history.folders.insert(key(1, 5), lasting("a"));
        assert!(
            history.may_be_one_folder((1, 5), (2, 5)),
            "one side unknown"
        );
        history.folders.insert(key(2, 5), lasting("b"));
        assert!(!history.may_be_one_folder((1, 5), (2, 5)));
        history.folders.insert(key(3, 5), lasting("a"));
        assert!(history.may_be_one_folder((1, 5), (3, 5)));
    }

    /// Two Cellixes reading a record from before at once leave one valid record with its entry.
    #[test]
    fn two_reading_a_record_from_before_at_once_leave_one_valid_record() {
        let (home, _dir, root) = approved();
        from_before(&root);
        let home = dunce::canonicalize(home.path()).unwrap();
        let start = std::sync::Arc::new(std::sync::Barrier::new(4));
        let readers: Vec<_> = (0..4)
            .map(|_| {
                let (home, root, start) = (home.clone(), root.clone(), start.clone());
                std::thread::spawn(move || {
                    crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home));
                    start.wait();
                    History::read(&root).map(|h| h.revisions.len())
                })
            })
            .collect();
        for reader in readers {
            assert_eq!(reader.join().unwrap().unwrap(), 1);
        }
        let history = History::read(&root).unwrap();
        assert!(history.workspace_recorded());
        assert_eq!(history.folders.len(), 1);
    }

    /// Where adding the entry can't be written, the record stays as it was and the read's
    /// yes stands.
    #[test]
    fn a_failed_rewrite_leaves_the_record_and_the_yes() {
        use std::os::unix::fs::PermissionsExt;
        let (_home, _dir, root) = approved();
        let old = from_before(&root);
        let folder = record_path(&root).parent().unwrap().to_owned();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o500)).unwrap();
        let read = History::read(&root);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(read.unwrap().revisions.len(), 1);
        assert_eq!(record_json(&root), old);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_reads_as_its_volumes_uuid_with_its_inode_and_birth() {
        let dir = tempfile::tempdir().unwrap();
        let (_, seen) = open(dir.path()).unwrap();
        let lasting = seen.lasting.clone().unwrap();
        let Volume::Uuid(uuid) = &lasting.volume else {
            panic!("{seen:?}")
        };
        assert_eq!(uuid.len(), 32);
        // A temporary folder is on the Data volume, mounted where it is in use.
        assert_eq!(
            (lasting.mount.on.as_str(), lasting.mount.kind.as_str()),
            ("/System/Volumes/Data", "apfs")
        );
        assert_eq!(lasting.inode, seen.inode);
        assert!(lasting.birth.is_some());
        // Another folder on the same volume: the same volume, another inode and birth.
        let other = tempfile::tempdir_in(dir.path()).unwrap();
        let (_, again) = open(other.path()).unwrap();
        let again = again.lasting.unwrap();
        assert_eq!(again.volume, lasting.volume);
        assert_ne!(again.inode, lasting.inode);
        // Its device and inode alone, as for a workspace with no record: no volume read.
        assert!(
            super::seen(&File::open(dir.path()).unwrap())
                .unwrap()
                .lasting
                .is_none()
        );
    }

    /// The rule as another record uses it (Desktop's kept state, #107): a folder read once,
    /// its lasting identity kept as JSON and read back, then the folder checked against it
    /// after a restart, once replaced, and on a volume that can't be identified; and a link to
    /// it isn't read as it.
    #[test]
    fn one_rule_serves_every_record_that_names_a_folder() {
        no_restart();
        let dir = tempfile::tempdir().unwrap();
        let seen = identify(dir.path()).unwrap();
        let pair = (seen.device, seen.inode);
        let lasting = seen
            .lasting
            .clone()
            .expect("a temporary folder's volume is identified");
        assert!(lasting.well_formed());
        let kept: Lasting =
            serde_json::from_str(&serde_json::to_string(&lasting).unwrap()).unwrap();
        assert_eq!(kept, lasting);
        assert_eq!(same_folder(pair, Some(&kept), &seen), Ok(()));
        assert_eq!(same_folder(pair, None, &seen), Ok(()));

        restart(7);
        let after = identify(dir.path()).unwrap();
        assert_ne!((after.device, after.inode), pair);
        assert_eq!(same_folder(pair, Some(&kept), &after), Ok(()));
        assert_eq!(same_folder(pair, None, &after), Err(Mismatch::DiskIdentity));
        restart_into(7, other_birth);
        let replaced = identify(dir.path()).unwrap();
        assert_eq!(
            same_folder(pair, Some(&kept), &replaced),
            Err(Mismatch::Replaced)
        );
        unidentified(7);
        let unknown = identify(dir.path()).unwrap();
        assert_eq!(
            same_folder(pair, Some(&kept), &unknown),
            Err(Mismatch::Unidentified)
        );
        no_restart();

        let link = dir.path().with_extension("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        let followed = identify(&link);
        std::fs::remove_file(&link).unwrap();
        assert!(followed.is_err(), "read through a link: {followed:?}");
    }
}
