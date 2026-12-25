//! Kitty's file transfer over the tty, OSC 5113: the explicit way files cross an SSH session
//! when the terminal can't hand over OS file objects. Save to Local sends a regular file to
//! the terminal, which asks the person and writes it on their own machine; Receive Files asks
//! the terminal for a file on its machine and writes it into the Explorer's folder, through a
//! hidden temporary so a denial, a cancel or an error leaves no half destination.
//!
//! The protocol, kitty's `file-transfer-protocol.rst`: packets are `ESC ] 5113 ; key=value ;
//! ... ST`, names and data base64, an action `send` then a consented `file`, data chunks of at
//! most 4,096 bytes and `end_data`, then `finish`; `receive` with a path query, the terminal's
//! consent and listing, then `file` requests and its data. The terminal's replies are
//! `status` packets, and every transfer needs its consent: a terminal without the protocol
//! answers nothing, and this says so rather than pretending a file arrived.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The bytes one data packet carries, the protocol's most.
const CHUNK: usize = 4096;
/// Packets sent in one turn, so a large file streams without holding the window.
const CHUNKS_A_TURN: usize = 8;
/// The session's id, safe by the protocol's rules: one transfer at a time here.
const ID: &str = "cellix";
/// How long a terminal has to answer before it's taken for one without the protocol.
const PATIENCE: Duration = Duration::from_secs(30);

/// What a terminal's `TERM` says about kitty's file transfer, OSC 5113.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Kitty,
    /// A multiplexer in front of a terminal: kitty's protocol doesn't pass through it whole,
    /// so this is a known no, said as one.
    Multiplexer,
    Other,
}

pub fn support(term: &str) -> Support {
    if term.starts_with("xterm-kitty") {
        Support::Kitty
    } else if term.starts_with("tmux") || term.starts_with("screen") || term.contains("zellij") {
        Support::Multiplexer
    } else {
        Support::Other
    }
}

/// Whether this terminal is one known to take OSC 5113: kitty's, whose `TERM` says so. The
/// terminal asks the person before anything is read or written; nothing here assumes another
/// terminal, a multiplexer or an SSH host has it.
pub fn supported() -> bool {
    std::env::var("TERM").is_ok_and(|term| support(&term) == Support::Kitty)
}

/// Why this terminal can't take or send files, naming what does work instead. A kitty that
/// somehow reached here still gets the honest words, not a promise.
pub fn missing() -> String {
    let term = std::env::var("TERM").unwrap_or_default();
    match support(&term) {
        Support::Kitty => "Kitty's file transfer didn't answer here: the terminal asked nothing,                            so nothing was sent. Try again, or use scp"
            .to_string(),
        Support::Multiplexer => "This terminal is behind tmux or Zellij, which don't pass kitty's                                  file transfer through: run Cellix outside the multiplexer, or                                  use scp"
            .to_string(),
        Support::Other => "This terminal doesn't offer kitty's file transfer (OSC 5113): run                            Cellix in kitty, or use scp"
            .to_string(),
    }
}

/// A number of bytes as a short size, for what a space check says.
fn bytes_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1_000_000_000.0)
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} kB", bytes as f64 / 1_000.0)
    } else {
        format!("{bytes} B")
    }
}

/// Why `size` bytes can't go into `folder`, given how much room is free there. None when they
/// fit. The check is made before the terminal sends a byte.
fn space_problem(free: u64, size: u64, folder: &Path) -> Option<String> {
    (free < size).then(|| {
        format!(
            "{} has {} free, and the file is {}, so nothing was written",
            folder.display(),
            bytes_text(free),
            bytes_text(size)
        )
    })
}

/// The room free in `folder`, where the system can say: Unix's `statvfs`.
#[cfg(unix)]
pub(crate) fn free_space(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: a valid path and a zeroed statvfs; the call writes only into it.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    let asked = unsafe { libc::statvfs(name.as_ptr(), &mut stat) };
    (asked == 0).then(|| (stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
pub(crate) fn free_space(_folder: &Path) -> Option<u64> {
    None
}

/// What a transfer is doing, for the words the app says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The terminal is being asked to accept the transfer.
    Consent,
    /// A file's metadata was sent; its data waits on the terminal's start.
    Started,
    /// Its data is going out.
    Sending,
    /// Its last data went; the terminal is asked to close it.
    Ending,
    /// A file was asked for; the terminal is asked to accept the transfer.
    ReceiveConsent,
    /// The terminal listed what it has.
    Listing,
    /// Its data is coming in.
    Receiving,
    /// A cancel was sent; the terminal's answer is waited on, for a moment, so its reply is
    /// read as a message and not as keys.
    Cancelling,
}

/// What the last transfer came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The terminal took the files; it saves them where it chose, after asking.
    Sent {
        files: usize,
    },
    /// A file came from the terminal into this folder.
    Received {
        path: PathBuf,
    },
    /// The person at the terminal said no.
    Declined,
    Cancelled,
    Failed(String),
}

/// A transfer under way, or the one just ended until its outcome is taken.
#[derive(Default)]
pub struct Transfer {
    active: Option<Active>,
    outcome: Option<Outcome>,
    /// What to write to the terminal, drained by the app each turn.
    pub outgoing: Vec<String>,
    since: Option<Instant>,
}

enum Active {
    Send {
        stage: Stage,
        files: Vec<PathBuf>,
        which: usize,
        reading: Option<File>,
        /// Bytes sent of the file open now, and the size it declared to the terminal.
        at: u64,
        declared: u64,
    },
    Receive {
        stage: Stage,
        target: PathBuf,
        temp: PathBuf,
        sink: Option<File>,
        got: u64,
        fid: Option<String>,
        size: Option<u64>,
    },
}

impl Transfer {
    /// Whether a transfer is waiting on the terminal, and so its messages are to be read.
    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    /// Takes the last outcome, once.
    pub fn take_outcome(&mut self) -> Option<Outcome> {
        self.outcome.take()
    }

    /// Sends `path` to the terminal, which asks the person and writes it on its machine. The
    /// transfer starts by asking its consent; nothing is sent before it answers.
    pub fn send(&mut self, path: PathBuf) -> Result<(), String> {
        if self.active.is_some() {
            return Err("A file transfer is already under way".to_string());
        }
        if !path.is_file() {
            return Err("Only regular files can be sent to the terminal".to_string());
        }
        if path.file_name().and_then(|name| name.to_str()).is_none() {
            return Err("The file's name isn't UTF-8, so the terminal can't take it".to_string());
        }
        self.outcome = None;
        self.outgoing.push(packet(&[
            ("ac", "send".to_string()),
            ("id", ID.to_string()),
        ]));
        self.active = Some(Active::Send {
            stage: Stage::Consent,
            files: vec![path],
            which: 0,
            reading: None,
            at: 0,
            declared: 0,
        });
        self.since = Some(Instant::now());
        Ok(())
    }

    /// Asks the terminal for a file on its own machine, at `local` (an absolute path or one
    /// under `~`), writing it at `target` through a hidden temporary beside it. `replace` says
    /// the person agreed to write over a file already there.
    pub fn receive(&mut self, local: String, target: PathBuf, replace: bool) -> Result<(), String> {
        if self.active.is_some() {
            return Err("A file transfer is already under way".to_string());
        }
        if !(local.starts_with('/') || local.starts_with("~/")) {
            return Err(
                "Name the file by an absolute path on your computer, or one under ~".to_string(),
            );
        }
        let Some(parent) = target.parent() else {
            return Err("The folder to receive into is gone".to_string());
        };
        if !parent.is_dir() {
            return Err(format!("{} isn't a folder", parent.display()));
        }
        if target.exists() && !replace {
            return Err(format!("{} is already there", target.display()));
        }
        let (temp, sink) = match receive_temp(parent) {
            Ok(made) => made,
            Err(e) => return Err(format!("Couldn't start the file: {e}")),
        };
        self.outcome = None;
        self.outgoing.push(packet(&[
            ("ac", "receive".to_string()),
            ("id", ID.to_string()),
            ("sz", "1".to_string()),
        ]));
        self.outgoing.push(packet(&[
            ("ac", "file".to_string()),
            ("id", ID.to_string()),
            ("fid", "0".to_string()),
            ("n", b64(local.as_bytes())),
        ]));
        self.active = Some(Active::Receive {
            stage: Stage::ReceiveConsent,
            target,
            temp,
            sink: Some(sink),
            got: 0,
            fid: None,
            size: None,
        });
        self.since = Some(Instant::now());
        Ok(())
    }

    /// Stops a transfer: the terminal is told to cancel, and whatever came of it is dropped
    /// at once. A received file's temporary is removed: no half destination stays. The
    /// terminal's answer is waited on for a moment, so it is read as a message, not as keys.
    pub fn cancel(&mut self) {
        if self.active.is_none() {
            return;
        }
        self.outgoing.push(packet(&[
            ("ac", "cancel".to_string()),
            ("id", ID.to_string()),
        ]));
        if let Some(Active::Receive { temp, sink, .. }) = &mut self.active {
            drop(sink.take());
            let _ = fs::remove_file(temp);
        }
        match &mut self.active {
            Some(Active::Send { stage, .. }) | Some(Active::Receive { stage, .. }) => {
                *stage = Stage::Cancelling;
            }
            None => {}
        }
        self.since = Some(Instant::now());
    }

    /// One of the terminal's packets, its body after `5113;`.
    pub fn message(&mut self, body: &str) {
        let fields = fields(body);
        match fields.get("ac").copied().unwrap_or_default() {
            "status" => self.status(&fields),
            "file" => self.listed(&fields),
            "data" => self.data(&fields),
            "end_data" => self.end_data(&fields),
            _ => {}
        }
    }

    /// Sends what's due: a file's data as the terminal takes it. Called each turn of the app;
    /// one or a few chunks go at a time, never the whole file at once.
    pub fn tick(&mut self) {
        if self
            .since
            .is_some_and(|since| self.active.is_some() && since.elapsed() > PATIENCE)
        {
            self.outgoing.push(packet(&[
                ("ac", "cancel".to_string()),
                ("id", ID.to_string()),
            ]));
            self.finish(Outcome::Failed(
                "The terminal didn't answer: its file transfer isn't available here".to_string(),
            ));
            return;
        }
        if self.stage() == Some(Stage::Cancelling) {
            if self
                .since
                .is_some_and(|since| since.elapsed() > Duration::from_secs(1))
            {
                self.finish(Outcome::Cancelled);
            }
            return;
        }
        let mut failed = None;
        let mut ended = false;
        let which;
        {
            let Some(Active::Send {
                stage,
                reading,
                at,
                declared,
                files,
                which: current,
            }) = &mut self.active
            else {
                return;
            };
            if *stage != Stage::Sending {
                return;
            }
            let Some(file) = reading.as_mut() else {
                return;
            };
            which = *current;
            for _ in 0..CHUNKS_A_TURN {
                let mut chunk = vec![0u8; CHUNK];
                match file.read(&mut chunk) {
                    Ok(0) => {
                        // The size the terminal was promised is the size it gets: a file that
                        // changed while it was open is stopped, not sent short or long.
                        if *at != *declared {
                            failed = Some(format!(
                                "{} changed while it was being sent, so nothing was sent",
                                files[*current].display()
                            ));
                        } else {
                            ended = true;
                        }
                        break;
                    }
                    Ok(read) => {
                        chunk.truncate(read);
                        *at += read as u64;
                        if *at > *declared {
                            failed = Some(format!(
                                "{} grew while it was being sent, so nothing was sent",
                                files[*current].display()
                            ));
                            break;
                        }
                        self.outgoing.push(packet(&[
                            ("ac", "data".to_string()),
                            ("id", ID.to_string()),
                            ("fid", which.to_string()),
                            ("d", b64(&chunk)),
                        ]));
                    }
                    Err(e) => {
                        failed = Some(format!("Couldn't read {}: {e}", files[*current].display()));
                        break;
                    }
                }
            }
        }
        if let Some(why) = failed {
            self.outgoing.push(packet(&[
                ("ac", "cancel".to_string()),
                ("id", ID.to_string()),
            ]));
            self.finish(Outcome::Failed(why));
            return;
        }
        if ended {
            self.outgoing.push(packet(&[
                ("ac", "end_data".to_string()),
                ("id", ID.to_string()),
                ("fid", which.to_string()),
            ]));
            if let Some(Active::Send { stage, .. }) = &mut self.active {
                *stage = Stage::Ending;
            }
        }
        self.since = Some(Instant::now());
    }

    fn status(&mut self, fields: &HashMap<&str, &str>) {
        let Some(stage) = self.stage() else {
            return;
        };
        let status = fields
            .get("st")
            .map(|raw| text(raw).unwrap_or_else(|| (*raw).to_string()))
            .unwrap_or_default();
        let code = status
            .split([' ', ':'])
            .next()
            .unwrap_or_default()
            .to_string();
        if stage == Stage::Cancelling {
            if code == "CANCELED" {
                self.finish(Outcome::Cancelled);
            }
            return;
        }
        if code == "EPERM" {
            self.finish(Outcome::Declined);
            return;
        }
        if code == "CANCELED" {
            self.finish(Outcome::Cancelled);
            return;
        }
        if code.starts_with('E') {
            self.failed(&status);
            return;
        }
        match (stage, code.as_str()) {
            (Stage::Consent, "OK") => self.begin_file(),
            (Stage::Started, "STARTED") => {
                if let Some(Active::Send { stage, .. }) = &mut self.active {
                    *stage = Stage::Sending;
                }
                self.since = Some(Instant::now());
                self.tick();
            }
            (Stage::Ending, "OK") => self.next_file(),
            (Stage::ReceiveConsent, "OK") => {
                if let Some(Active::Receive { stage, .. }) = &mut self.active {
                    *stage = Stage::Listing;
                }
                self.since = Some(Instant::now());
            }
            (Stage::Listing, "OK") => {
                let (fid, target, size) = match &self.active {
                    Some(Active::Receive {
                        fid, target, size, ..
                    }) => (fid.clone(), target.clone(), *size),
                    _ => (None, PathBuf::new(), None),
                };
                let Some(fid) = fid else {
                    self.finish(Outcome::Failed(
                        "The terminal didn't list the file".to_string(),
                    ));
                    return;
                };
                // The size is known before a byte comes: say now when it can't fit, and
                // refuse a listing that won't say how large the file is, since its bytes
                // couldn't then be checked.
                let Some(size) = size else {
                    self.finish(Outcome::Failed(
                        "The terminal didn't say how large the file is, so nothing was written"
                            .to_string(),
                    ));
                    return;
                };
                if let Some(folder) = target.parent()
                    && let Some(free) = free_space(folder)
                    && let Some(why) = space_problem(free, size, folder)
                {
                    self.finish(Outcome::Failed(why));
                    return;
                }
                self.outgoing.push(packet(&[
                    ("ac", "file".to_string()),
                    ("id", ID.to_string()),
                    ("fid", fid),
                    ("tt", "simple".to_string()),
                ]));
                if let Some(Active::Receive { stage, .. }) = &mut self.active {
                    *stage = Stage::Receiving;
                }
                self.since = Some(Instant::now());
            }
            _ => {}
        }
    }

    fn listed(&mut self, fields: &HashMap<&str, &str>) {
        let listing = matches!(
            &self.active,
            Some(Active::Receive {
                stage: Stage::Listing,
                ..
            })
        );
        if !listing {
            return;
        }
        if fields.get("ft").copied().unwrap_or("regular") != "regular" {
            self.finish(Outcome::Failed(
                "Only regular files can be received".to_string(),
            ));
            return;
        }
        if let Some(Active::Receive { fid, size, .. }) = &mut self.active {
            if let Some(actual) = fields.get("st") {
                *fid = Some((*actual).to_string());
            }
            if let Some(found) = fields.get("sz").and_then(|raw| raw.parse::<u64>().ok()) {
                *size = Some(found);
            }
        }
    }

    fn data(&mut self, fields: &HashMap<&str, &str>) {
        let Some(raw) = fields.get("d") else {
            return;
        };
        let failure = self.take_data(raw);
        match failure {
            Some(why) => self.finish(Outcome::Failed(why)),
            None => self.since = Some(Instant::now()),
        }
    }

    /// Writes one data packet, and says why if it can't be written or would take the file
    /// past the size the terminal listed.
    fn take_data(&mut self, raw: &str) -> Option<String> {
        match &mut self.active {
            Some(Active::Receive {
                stage,
                sink,
                got,
                size,
                ..
            }) if *stage == Stage::Receiving => match STANDARD.decode(raw) {
                Ok(bytes) => match sink.as_mut() {
                    Some(sink) => match sink.write_all(&bytes) {
                        Ok(()) => {
                            *got += bytes.len() as u64;
                            match *size {
                                Some(limit) if *got > limit => Some(format!(
                                    "The terminal sent more than the {} bytes it listed, so \
                                     nothing was written",
                                    limit
                                )),
                                _ => None,
                            }
                        }
                        Err(e) => Some(format!("Couldn't write the received file: {e}")),
                    },
                    None => None,
                },
                Err(e) => Some(format!("The terminal's data was cut: {e}")),
            },
            _ => None,
        }
    }

    fn end_data(&mut self, fields: &HashMap<&str, &str>) {
        let Some(raw) = fields.get("d") else {
            self.finish_receive();
            return;
        };
        match self.take_data(raw) {
            Some(why) => self.finish(Outcome::Failed(why)),
            None => self.finish_receive(),
        }
    }

    fn begin_file(&mut self) {
        let (path, which) = match &self.active {
            Some(Active::Send { files, which, .. }) => (files[*which].clone(), *which),
            _ => return,
        };
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) => {
                self.finish(Outcome::Failed(format!(
                    "Couldn't read {}: {e}",
                    path.display()
                )));
                return;
            }
        };
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            self.finish(Outcome::Failed(
                "The file's name isn't UTF-8, so the terminal can't take it".to_string(),
            ));
            return;
        };
        let file = match File::open(&path) {
            Ok(file) => file,
            Err(e) => {
                self.finish(Outcome::Failed(format!(
                    "Couldn't read {}: {e}",
                    path.display()
                )));
                return;
            }
        };
        let mut fields = vec![
            ("ac", "file".to_string()),
            ("id", ID.to_string()),
            ("fid", which.to_string()),
            ("n", b64(name.as_bytes())),
            ("sz", meta.len().to_string()),
            ("ft", "regular".to_string()),
        ];
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fields.push(("prm", (meta.permissions().mode() & 0o7777).to_string()));
        }
        if let Ok(modified) = meta.modified()
            && let Ok(since) = modified.duration_since(UNIX_EPOCH)
        {
            fields.push(("mod", since.as_nanos().to_string()));
        }
        self.outgoing.push(packet(&fields));
        if let Some(Active::Send {
            stage,
            reading,
            at,
            declared,
            ..
        }) = &mut self.active
        {
            *stage = Stage::Started;
            *reading = Some(file);
            *at = 0;
            *declared = meta.len();
        }
        self.since = Some(Instant::now());
    }

    fn next_file(&mut self) {
        let (next, count) = match &self.active {
            Some(Active::Send { files, which, .. }) => (
                (*which + 1 < files.len()).then_some(*which + 1),
                files.len(),
            ),
            _ => return,
        };
        if let Some(next) = next {
            if let Some(Active::Send { which, .. }) = &mut self.active {
                *which = next;
            }
            self.begin_file();
            return;
        }
        self.outgoing.push(packet(&[
            ("ac", "finish".to_string()),
            ("id", ID.to_string()),
        ]));
        self.finish(Outcome::Sent { files: count });
    }

    fn finish_receive(&mut self) {
        let Some((target, temp, mut sink, got, size)) = (match &mut self.active {
            Some(Active::Receive {
                target,
                temp,
                sink,
                got,
                size,
                ..
            }) => Some((target.clone(), temp.clone(), sink.take(), *got, *size)),
            _ => None,
        }) else {
            return;
        };
        if let Some(sink) = sink.as_mut()
            && let Err(e) = sink.flush().and_then(|()| sink.sync_all())
        {
            let _ = fs::remove_file(temp);
            self.finish(Outcome::Failed(format!(
                "Couldn't write the received file: {e}"
            )));
            return;
        }
        if let Some(size) = size
            && size != got
        {
            let _ = fs::remove_file(temp);
            self.finish(Outcome::Failed(format!(
                "The terminal sent {got} of {size} bytes, so nothing was written"
            )));
            return;
        }
        if let Err(e) = fs::rename(&temp, &target) {
            let _ = fs::remove_file(temp);
            self.finish(Outcome::Failed(format!(
                "Couldn't put the received file at {}: {e}",
                target.display()
            )));
            return;
        }
        self.outgoing.push(packet(&[
            ("ac", "finish".to_string()),
            ("id", ID.to_string()),
        ]));
        self.finish(Outcome::Received { path: target });
    }

    fn failed(&mut self, status: &str) {
        self.finish(Outcome::Failed(format!(
            "The terminal couldn't do it: {status}"
        )));
    }

    fn stage(&self) -> Option<Stage> {
        match &self.active {
            Some(Active::Send { stage, .. }) | Some(Active::Receive { stage, .. }) => Some(*stage),
            None => None,
        }
    }

    /// Ends the transfer with `outcome`, dropping any received temporary not yet in place.
    fn finish(&mut self, outcome: Outcome) {
        if let Some(Active::Receive { temp, sink, .. }) = &mut self.active {
            drop(sink.take());
            let _ = fs::remove_file(temp);
        }
        self.active = None;
        self.since = None;
        self.outcome = Some(outcome);
    }
}

/// A packet's body as its fields: `ac=send;id=cellix`.
fn fields(body: &str) -> HashMap<&str, &str> {
    body.split(';')
        .filter_map(|part| part.split_once('='))
        .collect()
}

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// The text a base64 field holds, where it is base64 of UTF-8; the raw field otherwise.
fn text(raw: &str) -> Option<String> {
    STANDARD
        .decode(raw)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
}

/// One OSC 5113 packet.
fn packet(fields: &[(&str, String)]) -> String {
    let mut out = String::from("\x1b]5113;");
    for (index, (key, value)) in fields.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        out.push_str(key);
        out.push('=');
        out.push_str(value);
    }
    out.push_str("\x1b\\");
    out
}

/// A hidden temporary beside the file being received, opened so no other does.
fn receive_temp(folder: &Path) -> io::Result<(PathBuf, File)> {
    for n in 0..1000 {
        let path = folder.join(format!(".cellix-receive-{}-{n}", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free name for a received temporary"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packet's fields, as the terminal would read them.
    fn parsed(packet: &str) -> HashMap<String, String> {
        let body = packet
            .strip_prefix("\x1b]5113;")
            .and_then(|rest| rest.strip_suffix("\x1b\\"))
            .expect("an OSC 5113 packet");
        fields(body)
            .into_iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    /// A saved file goes out as kitty's protocol says: consent first, then its name in base64,
    /// its size and kind, data in chunks of no more than 4,096 bytes, and its end.
    #[test]
    fn a_send_is_consent_then_name_size_and_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a paper final.pdf");
        let bytes: Vec<u8> = (0..9000u32).map(|i| (i % 256) as u8).collect();
        fs::write(&path, &bytes).unwrap();
        let mut transfer = Transfer::default();
        transfer.send(path).unwrap();
        assert_eq!(parsed(&transfer.outgoing[0])["ac"], "send");
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"OK")));
        let file = parsed(&transfer.outgoing[1]);
        assert_eq!(file["ac"], "file");
        assert_eq!(
            text(&file["n"]).unwrap(),
            "a paper final.pdf",
            "the exact name"
        );
        assert_eq!(file["sz"], "9000");
        assert_eq!(file["ft"], "regular");
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"STARTED")));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !transfer
            .outgoing
            .iter()
            .any(|packet| parsed(packet)["ac"] == "end_data")
        {
            transfer.tick();
            assert!(Instant::now() < deadline, "the file never ended");
        }
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"OK")));
        let data: Vec<Vec<u8>> = transfer
            .outgoing
            .iter()
            .filter_map(|packet| {
                let p = parsed(packet);
                (p.get("ac").map(String::as_str) == Some("data"))
                    .then(|| STANDARD.decode(&p["d"]).unwrap())
            })
            .collect();
        assert!(data.len() >= 3, "more than one packet of data");
        assert!(data.iter().all(|chunk| chunk.len() <= CHUNK));
        assert_eq!(
            data.iter().map(Vec::len).sum::<usize>(),
            9000,
            "every byte went"
        );
        assert_eq!(
            transfer.take_outcome(),
            Some(Outcome::Sent { files: 1 }),
            "the terminal took it"
        );
    }

    /// The consent is the person's: a refusal ends the transfer with nothing sent.
    #[test]
    fn a_refused_send_sends_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.bin");
        fs::write(&path, b"x").unwrap();
        let mut transfer = Transfer::default();
        transfer.send(path).unwrap();
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"EPERM")));
        assert_eq!(transfer.take_outcome(), Some(Outcome::Declined));
        assert!(!transfer.outgoing.iter().any(|p| parsed(p)["ac"] == "file"));
    }

    /// The terminals that can and can't take files are named, and a full folder is said before
    /// a byte is asked for.
    #[test]
    fn only_a_kitty_takes_files_and_a_full_folder_is_said() {
        assert_eq!(support("xterm-kitty"), Support::Kitty);
        assert_eq!(support("tmux-256color"), Support::Multiplexer);
        assert_eq!(support("screen-256color"), Support::Multiplexer);
        assert_eq!(support("xterm-zellij"), Support::Multiplexer);
        assert_eq!(support("xterm-ghostty"), Support::Other);
        let full = space_problem(10, 11, Path::new("/work")).expect("too little room");
        assert!(full.contains("nothing was written"), "{full}");
        assert!(full.contains("free"), "{full}");
        assert!(space_problem(11, 10, Path::new("/work")).is_none());
    }

    /// A receive needs the size it will check the bytes against before any comes; more than
    /// that size fails as it arrives, and no temporary or target stays.
    #[test]
    fn a_receive_checks_its_size_and_leaves_nothing_on_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("taken.bin");
        let listing = |size: Option<u64>| {
            let mut body = format!(
                "ac=file;id=cellix;fid=0;st=f1;n={};ft=regular",
                b64(b"taken.bin")
            );
            if let Some(size) = size {
                body.push_str(&format!(";sz={size}"));
            }
            body
        };
        let status_ok = format!("ac=status;id=cellix;st={}", b64(b"OK"));

        // A listing that won't say the size is refused before any data.
        let mut transfer = Transfer::default();
        transfer
            .receive("~/taken.bin".to_string(), target.clone(), false)
            .unwrap();
        transfer.message(&status_ok);
        transfer.message(&listing(None));
        transfer.message(&status_ok);
        let why = match transfer.take_outcome() {
            Some(Outcome::Failed(why)) => why,
            other => panic!("not failed: {other:?}"),
        };
        assert!(why.contains("how large"), "{why}");
        assert!(!target.exists(), "nothing written");
        assert!(
            !fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".cellix-receive-")),
            "no temporary stays"
        );

        // A file that sends more than it listed fails while it arrives.
        let mut transfer = Transfer::default();
        transfer
            .receive("~/taken.bin".to_string(), target.clone(), false)
            .unwrap();
        transfer.message(&status_ok);
        transfer.message(&listing(Some(4)));
        transfer.message(&status_ok);
        assert!(
            transfer
                .outgoing
                .iter()
                .any(|packet| parsed(packet)["ac"] == "file" && parsed(packet).contains_key("tt")),
            "the data was asked for"
        );
        transfer.message(&format!("ac=data;id=cellix;fid=f1;d={}", b64(b"abcde")));
        let why = match transfer.take_outcome() {
            Some(Outcome::Failed(why)) => why,
            other => panic!("not failed: {other:?}"),
        };
        assert!(why.contains("more than the 4 bytes"), "{why}");
        assert!(!target.exists(), "nothing written");

        // The same destination then takes the right bytes whole.
        let mut transfer = Transfer::default();
        transfer
            .receive("~/taken.bin".to_string(), target.clone(), false)
            .unwrap();
        transfer.message(&status_ok);
        transfer.message(&listing(Some(4)));
        transfer.message(&status_ok);
        transfer.message(&format!("ac=data;id=cellix;fid=f1;d={}", b64(b"abcd")));
        transfer.message("ac=end_data;id=cellix;fid=f1");
        assert_eq!(
            transfer.take_outcome(),
            Some(Outcome::Received {
                path: target.clone()
            })
        );
        assert_eq!(fs::read(&target).unwrap(), b"abcd");
    }

    /// A file that grows or shrinks while it's open is stopped, not sent at a size other than
    /// the one the terminal agreed to.
    #[test]
    fn a_file_that_changes_while_it_is_sent_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("moving.bin");
        fs::write(&path, b"abcd").unwrap();
        let mut transfer = Transfer::default();
        transfer.send(path.clone()).unwrap();
        let ok = format!("ac=status;id=cellix;st={}", b64(b"OK"));
        transfer.message(&ok);
        // It grew after the size went to the terminal.
        let mut grown = fs::read(&path).unwrap();
        grown.extend_from_slice(b"efgh");
        fs::write(&path, &grown).unwrap();
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"STARTED")));
        let why = match transfer.take_outcome() {
            Some(Outcome::Failed(why)) => why,
            other => panic!("not failed: {other:?}"),
        };
        assert!(why.contains("grew"), "{why}");
        assert!(
            !transfer
                .outgoing
                .iter()
                .any(|packet| parsed(packet)["ac"] == "data"),
            "no bytes went"
        );

        // A file that shrank is caught at its end.
        let path = dir.path().join("shrinking.bin");
        fs::write(&path, b"abcdefgh").unwrap();
        let mut transfer = Transfer::default();
        transfer.send(path.clone()).unwrap();
        transfer.message(&ok);
        fs::write(&path, b"abcd").unwrap();
        transfer.message(&format!("ac=status;id=cellix;st={}", b64(b"STARTED")));
        let why = match transfer.take_outcome() {
            Some(Outcome::Failed(why)) => why,
            other => panic!("not failed: {other:?}"),
        };
        assert!(why.contains("changed"), "{why}");
        assert!(
            !transfer
                .outgoing
                .iter()
                .any(|packet| parsed(packet)["ac"] == "end_data"),
            "it never ended as sent"
        );
    }
}
