//! A local participant can request reviewable work and retrieve its state. Its grant
//! comes from the launcher. Every file operation is relative to the selected directory.
use super::{Event, New};
use rustix::fs::{Mode, OFlags, mkdirat, openat};
use serde::Serialize;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub struct Participant {
    root: File,
    name: String,
}

#[derive(Serialize)]
pub struct Receipt {
    pub task: String,
    pub status: &'static str,
}

const LIMIT: u64 = 8 * 1024 * 1024;

pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The journal's lock, released explicitly on every way out. A process another thread
/// forks between our open and its exec holds a copy of the descriptor, and an flock belongs
/// to the open file, so closing ours alone could leave the next request blocked until that
/// child execs. A request that meets a lock still held waits a moment for it, as the Brief's
/// journal lock does.
struct Held(File);

impl Held {
    fn acquire(file: File) -> io::Result<Self> {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self(file)),
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::other("The workspace log is busy. Try again."));
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn file_at(dir: &File, name: &str, flags: OFlags) -> io::Result<File> {
    let fd = openat(
        dir,
        name,
        flags | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::RUSR | Mode::WUSR,
    )?;
    let file = File::from(fd);
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o022 != 0
        || meta.uid() != rustix::process::geteuid().as_raw()
    {
        return Err(io::Error::other("Workspace log unavailable."));
    }
    Ok(file)
}

impl Participant {
    pub fn new(root: &Path, name: &str) -> io::Result<Self> {
        if !valid_name(name) {
            return Err(io::Error::other("Invalid participant name."));
        }
        let root = File::open(root)?;
        if !root.metadata()?.is_dir() {
            return Err(io::Error::other("Select a workspace directory."));
        }
        Ok(Self {
            root,
            name: name.into(),
        })
    }

    fn log(&self, create: bool) -> io::Result<File> {
        if create {
            match mkdirat(&self.root, ".cellix", Mode::RWXU) {
                Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let dir = File::from(openat(
            &self.root,
            ".cellix",
            OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
        )?);
        let meta = dir.metadata()?;
        if meta.mode() & 0o022 != 0 || meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(io::Error::other(
                "Workspace metadata must be writable only by its owner.",
            ));
        }
        if create {
            let mut ignore = file_at(
                &dir,
                ".gitignore",
                OFlags::RDWR | OFlags::CREATE | OFlags::APPEND,
            )?;
            let _held = Held::acquire(ignore.try_clone()?)?;
            let mut contents = String::new();
            if (&mut ignore).take(32769).read_to_string(&mut contents)? > 32768 {
                return Err(io::Error::other("Ignore file is too large."));
            }
            if !contents.lines().any(|s| s == "todos.jsonl") {
                if contents.is_empty() {
                    ignore.write_all(crate::tasks::IGNORED.as_bytes())?;
                } else {
                    ignore.write_all(b"\ntodos.jsonl\n")?;
                }
            }
        }
        let flags = if create {
            OFlags::RDWR | OFlags::APPEND | OFlags::CREATE
        } else {
            OFlags::RDONLY
        };
        file_at(&dir, "todos.jsonl", flags)
    }

    pub fn task(&self, key: &str, request: Option<(&str, &[String])>) -> io::Result<Receipt> {
        if !valid_name(key) {
            return Err(io::Error::other("Invalid work key."));
        }
        let description = if let Some((outcome, criteria)) = request {
            if !plain(outcome, 240)
                || !(1..=8).contains(&criteria.len())
                || criteria.iter().any(|c| !plain(c, 240))
            {
                return Err(io::Error::other(
                    "Supply a bounded outcome and one to eight acceptance criteria.",
                ));
            }
            Some(format!("Acceptance criteria\n{}", criteria.join("\n")))
        } else {
            None
        };
        let mut held = Held::acquire(self.log(request.is_some())?)?;
        let file = &mut held.0;
        file.rewind()?;
        let mut data = Vec::new();
        (&mut *file).take(LIMIT + 1).read_to_end(&mut data)?;
        if data.len() as u64 > LIMIT || !data.is_empty() && !data.ends_with(b"\n") {
            return Err(io::Error::other("Work log needs local review."));
        }
        let events: Vec<Event> = data
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .map(serde_json::from_slice)
            .collect::<Result<_, _>>()
            .map_err(|_| io::Error::other("Work log contains an unreadable event."))?;
        let (items, next) = super::checked_replay(&events)?;
        let source = format!("mcp:{}", self.name);
        let id = format!("mcp.{}.{key}", self.name);
        if let Some(Event::Add {
            source: owner,
            text,
            description: stored,
            ..
        }) = events
            .iter()
            .find(|e| matches!(e,Event::Add{id:added,..} if added==&id))
        {
            if owner != &source
                || request.is_some_and(|(outcome, _)| {
                    text != outcome || description.as_ref() != Some(stored)
                })
            {
                return Err(io::Error::other(
                    "Work key is unavailable for this request.",
                ));
            }
            // Removal permanently retires this grant, even if a native writer
            // creates an unrelated task under the same id later.
            let recreated = events
                .iter()
                .filter(|e| matches!(e, Event::Add { id: added, .. } if added == &id))
                .nth(1)
                .is_some();
            let removed = recreated
                || events
                    .iter()
                    .any(|e| matches!(e, Event::Remove { id: removed, .. } if removed == &id));
            let status = match items.iter().find(|i| i.id == id) {
                _ if removed => "removed",
                None => "removed",
                Some(item)
                    if &item.source != owner
                        || &item.text != text
                        || &item.description != stored =>
                {
                    "scope_changed"
                }
                Some(item) => match item.effective {
                    super::State::Todo => "awaiting_approval",
                    super::State::Doing => "in_progress",
                    super::State::Done => "awaiting_validation",
                },
            };
            return Ok(Receipt { task: id, status });
        }
        let Some((outcome, _)) = request else {
            return Err(io::Error::other("Unknown work key."));
        };
        if items.iter().any(|i| i.id == id)
            || items
                .iter()
                .filter(|i| i.source == source && i.effective != super::State::Done)
                .count()
                >= 5
        {
            return Err(io::Error::other(
                "Pending work limit reached or key unavailable.",
            ));
        }
        let event = New {
            text: outcome,
            source: &source,
            owner: crate::compass::YOU,
            description: description.as_deref().unwrap_or_default(),
            ..Default::default()
        }
        .event(&id, next);
        let mut line = serde_json::to_vec(&event)?;
        line.push(b'\n');
        if (data.len() + line.len()) as u64 > LIMIT {
            return Err(io::Error::other("Work log has reached the size limit."));
        }
        file.write_all(&line)?;
        file.sync_data()?;
        Ok(Receipt {
            task: id,
            status: "awaiting_approval",
        })
    }
}

fn plain(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.len() <= limit && !text.chars().any(char::is_control)
}
