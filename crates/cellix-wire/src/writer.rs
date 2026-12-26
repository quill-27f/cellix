//! A writer for one client: a thread that writes and nothing else, and one queue to it, so a
//! client that has stopped reading holds up nobody (#411). The server's loop hands a message
//! over and never waits: the lock is held only to put in or take out.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::conn::{Receipt, Went};
use crate::{Message, frame, invalid};

/// Bytes unsent from which a client is behind: what can be made later isn't made for it.
const BEHIND: usize = 1 << 20;
/// Bytes of what's said once that may wait for a client, before it's let go of: a largest
/// message, and as much as makes it behind.
const ONCE: usize = crate::MAX_FRAME as usize + BEHIND;
/// How long what's owed to a client that was let go of may still take, however it gets on.
const DRAIN: Duration = Duration::from_secs(5);
/// The most given to one write, so what's unsent is told as it goes.
const PIECE: usize = 64 << 10;

/// Shuts a connection both ways, from any thread: a write that stands in it ends.
pub type Shut = Arc<dyn Fn() + Send + Sync>;

/// How much may wait for a client, and how long.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub behind: usize,
    pub once: usize,
    pub drain: Duration,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            behind: BEHIND,
            once: ONCE,
            drain: DRAIN,
        }
    }
}

/// The writers a process has, for it to wait for as it ends.
#[derive(Clone, Default)]
pub struct Writers(Arc<(Mutex<Alive>, Condvar)>);

#[derive(Default)]
struct Alive {
    /// No more begin: the process is ending, and has counted them.
    sealed: bool,
    next: u64,
    shut: HashMap<u64, Shut>,
}

impl Writers {
    fn alive(&self) -> MutexGuard<'_, Alive> {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn enter(&self, shut: Shut) -> Option<Ticket> {
        let mut alive = self.alive();
        if alive.sealed {
            return None;
        }
        alive.next += 1;
        let number = alive.next;
        alive.shut.insert(number, shut);
        Some(Ticket(self.clone(), number))
    }

    /// Lets no more begin, and waits up to `within` for those there are, all together. Those
    /// that still write then are shut. Says whether all were done by themselves.
    pub fn finish(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        let mut alive = self.alive();
        alive.sealed = true;
        while !alive.shut.is_empty() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                let shut: Vec<_> = alive.shut.values().cloned().collect();
                drop(alive);
                shut.iter().for_each(|shut| shut());
                return false;
            }
            let waited = self.0.1.wait_timeout(alive, left);
            alive = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.alive().shut.len()
    }
}

/// One writer's place among them, given back as its thread ends.
struct Ticket(Writers, u64);

impl Drop for Ticket {
    fn drop(&mut self) {
        self.0.alive().shut.remove(&self.1);
        self.0.0.1.notify_all();
    }
}

enum Piece<Out> {
    Bytes(Vec<u8>),
    /// Made into bytes as its turn comes, as a picture: what it holds is shared till then.
    Later(Out, bool),
}

struct Entry<Out> {
    piece: Piece<Out>,
    /// Bytes it's counted as, until they're written.
    size: usize,
    /// Said once: it can't be made anew.
    once: bool,
    receipt: Receipt,
}

struct Line<Out> {
    waiting: VecDeque<Entry<Out>>,
    /// Bytes not written yet, with those the writer has in hand, and of these what's said once.
    unsent: usize,
    once: usize,
    /// No more comes: once all is written, the connection is closed.
    closing: bool,
    failed: bool,
    /// The writer's thread is done with the connection.
    done: bool,
}

struct Shared<Out> {
    line: Mutex<Line<Out>>,
    changed: Condvar,
    room: Room,
    shut: Shut,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl<Out> Shared<Out> {
    fn line(&self) -> MutexGuard<'_, Line<Out>> {
        self.line.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nothing more goes. What waited is thrown away, and whoever asked after it is told.
    fn fail(&self) {
        let thrown = {
            let mut line = self.line();
            if line.failed {
                return;
            }
            line.failed = true;
            line.unsent = 0;
            line.once = 0;
            std::mem::take(&mut line.waiting)
        };
        for entry in &thrown {
            entry.receipt.settle(Went::Failed);
        }
        (self.shut)();
        self.changed.notify_all();
        (self.wake)();
    }

    /// `n` bytes of an entry went, or needn't.
    fn went(&self, n: usize, once: bool) {
        let mut line = self.line();
        let was = line.unsent;
        line.unsent = was.saturating_sub(n);
        if once {
            line.once = line.once.saturating_sub(n);
        }
        let under = was >= self.room.behind && line.unsent < self.room.behind;
        drop(line);
        if under {
            (self.wake)();
        }
    }
}

/// The loop's end of a client's writer.
pub(crate) struct Queued<Out: Message>(Arc<Shared<Out>>);

impl<Out: Message> Queued<Out> {
    /// Starts one, or gives None where the process is ending and has counted its writers.
    pub(crate) fn start(
        writer: Box<dyn Write + Send>,
        shut: Shut,
        room: Room,
        writers: &Writers,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let ticket = writers.enter(shut.clone())?;
        let shared = Arc::new(Shared {
            line: Mutex::new(Line {
                waiting: VecDeque::new(),
                unsent: 0,
                once: 0,
                closing: false,
                failed: false,
                done: false,
            }),
            changed: Condvar::new(),
            room,
            shut,
            wake: Box::new(wake),
        });
        let its = shared.clone();
        std::thread::spawn(move || {
            run(&its, writer);
            its.line().done = true;
            its.changed.notify_all();
            drop(ticket);
        });
        Some(Self(shared))
    }

    /// Hands a message over, to be written after all before it. An error where the connection
    /// has failed, or takes so little that what can't be made anew has no room.
    pub(crate) fn send(
        &self,
        msg: &Out,
        deflate: bool,
        encoded: impl FnOnce() -> io::Result<Vec<u8>>,
    ) -> io::Result<Receipt> {
        let (piece, size) = match msg.later() {
            Some(later) => {
                let size = later.trailing().map_or(0, <[u8]>::len);
                if size > crate::MAX_FRAME as usize {
                    return Err(invalid("a frame longer than a frame may be"));
                }
                (Piece::Later(later, deflate), size)
            }
            None => {
                let bytes = encoded()?;
                let size = bytes.len();
                (Piece::Bytes(bytes), size)
            }
        };
        self.push(piece, size, msg.once())
    }

    pub(crate) fn send_bytes(&self, bytes: Vec<u8>) -> io::Result<Receipt> {
        let size = bytes.len();
        self.push(Piece::Bytes(bytes), size, true)
    }

    fn push(&self, piece: Piece<Out>, size: usize, once: bool) -> io::Result<Receipt> {
        let receipt = Receipt::new(Went::Waiting);
        let mut line = self.0.line();
        if line.failed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if once && line.once + size > self.0.room.once {
            drop(line);
            self.0.fail();
            return Err(io::ErrorKind::WriteZero.into());
        }
        line.unsent += size;
        if once {
            line.once += size;
        }
        line.waiting.push_back(Entry {
            piece,
            size,
            once,
            receipt: receipt.clone(),
        });
        drop(line);
        self.0.changed.notify_all();
        Ok(receipt)
    }

    pub(crate) fn behind(&self) -> bool {
        self.0.line().unsent >= self.0.room.behind
    }

    /// Whether `more` bytes that are said once, beside those that wait here, are too many.
    pub(crate) fn over(&self, more: usize) -> bool {
        self.0.line().once.saturating_add(more) > self.0.room.once
    }

    pub(crate) fn failed(&self) -> bool {
        self.0.line().failed
    }
}

/// Let go of: what's owed is still written, then the connection is closed. The deadline is kept
/// from outside, as a write to one that trickles, or doesn't read, may stand for good.
impl<Out: Message> Drop for Queued<Out> {
    fn drop(&mut self) {
        let mut line = self.0.line();
        line.closing = true;
        let owed = line.unsent > 0 || !line.waiting.is_empty();
        let until = Instant::now() + self.0.room.drain;
        drop(line);
        self.0.changed.notify_all();
        if !owed {
            return;
        }
        let shared = self.0.clone();
        std::thread::spawn(move || {
            let mut line = shared.line();
            while !line.done {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    drop(line);
                    shared.fail();
                    return;
                }
                let waited = shared.changed.wait_timeout(line, left);
                line = waited.unwrap_or_else(|e| e.into_inner()).0;
            }
        });
    }
}

/// The writer's thread: one entry after another, until it's let go of and all went, or a write
/// fails. The one place that looks for what to write next.
fn run<Out: Message>(shared: &Shared<Out>, mut writer: Box<dyn Write + Send>) {
    loop {
        let entry = {
            let mut line = shared.line();
            loop {
                if line.failed {
                    return;
                }
                if let Some(entry) = line.waiting.pop_front() {
                    break entry;
                }
                if line.closing {
                    return;
                }
                line = (shared.changed.wait(line)).unwrap_or_else(|e| e.into_inner());
            }
        };
        let mut left = entry.size;
        let wrote = write_entry(shared, &mut writer, &entry, &mut left);
        if wrote.is_err() {
            let awaited = entry.receipt.settle(Went::Failed);
            shared.fail();
            // It may have failed before, from outside, with this one still in hand.
            if awaited {
                (shared.wake)();
            }
            return;
        }
        // Deflated, it took less than it was counted as.
        shared.went(left, entry.once);
        let awaited = entry.receipt.settle(Went::Written);
        if writer.flush().is_err() {
            shared.fail();
            return;
        }
        if awaited {
            (shared.wake)();
        }
    }
}

fn write_entry<Out: Message>(
    shared: &Shared<Out>,
    writer: &mut Box<dyn Write + Send>,
    entry: &Entry<Out>,
    left: &mut usize,
) -> io::Result<()> {
    let mut give = |mut bytes: &[u8]| -> io::Result<()> {
        while !bytes.is_empty() {
            if shared.line().failed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            match writer.write(&bytes[..bytes.len().min(PIECE)]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    bytes = &bytes[n..];
                    let counted = n.min(*left);
                    *left -= counted;
                    shared.went(counted, entry.once);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // The connection's own limit for a write passed with nothing taken.
                Err(e) => return Err(e),
            }
        }
        Ok(())
    };
    match &entry.piece {
        Piece::Bytes(bytes) => give(bytes),
        Piece::Later(msg, deflate) => {
            let packed = deflate.then(|| msg.packed()).flatten();
            let msg = packed.as_ref().unwrap_or(msg);
            let mut head = Vec::new();
            crate::write(&mut head, msg, *deflate)?;
            let bytes = msg.trailing().unwrap_or_default();
            // As `write_bytes` frames them, without a copy of them.
            if bytes.len() > crate::MAX_FRAME as usize {
                return Err(invalid("a frame longer than a frame may be"));
            }
            head.push(frame::BYTES);
            head.extend((bytes.len() as u32).to_be_bytes());
            give(&head)?;
            give(bytes)
        }
    }
}
