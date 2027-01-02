//! One physical Vitrine console per guest. Its child PTYs have independent
//! lifetimes, sizes, VT parsers and Cellix handshakes. No terminal output
//! (including escape sequences from a child) is ever read as a control frame.
use super::{Context, Duration, Output, Pty, PtySize, Zeroizing, mpsc, thread};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::{Arc, Weak},
    time::Instant,
};

#[derive(Clone, Default)]
pub(super) struct Console {
    bridge: Rc<RefCell<Option<Bridge>>>,
    held: Rc<RefCell<Weak<()>>>,
    /// The lease of a console this let go of, until its helper has put the guest's terminal
    /// back and the connection has ended.
    closing: Rc<RefCell<Weak<()>>>,
    /// The ways to this guest's loopback, one set for the physical console and not one a
    /// workspace: every workspace on the guest shares the door and its page-connection slots.
    ports: Rc<RefCell<Option<Ports>>>,
    carries: Rc<std::cell::Cell<bool>>,
    /// How many workspaces hold the door: the ports and every page connection go when the last
    /// lets go, though the console stays for the shells on it.
    owners: Rc<std::cell::Cell<usize>>,
}

struct Ports {
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    door: crate::door::Door,
    server: crate::door::Server,
}

/// What a port channel's helper may send before it has credit: the helper's own `WINDOW`
/// (`console_main.py`, which a test keeps equal to this).
pub(super) const WINDOW: u64 = 262_144;

struct Bridge {
    pty: Pty,
    partial: Vec<u8>,
    queues: HashMap<u64, VecDeque<Output>>,
    /// Port channels (#179): what the guest says on each, for the door's pump.
    ports: HashMap<u64, VecDeque<crate::door::Event>>,
    /// What each port channel's helper may still send: the window it starts with, plus the
    /// credit given, minus what has come. Past it the helper is not keeping its word.
    allowance: HashMap<u64, u64>,
    /// Port channels already ended as bad: what they say after is not heard.
    over: std::collections::HashSet<u64>,
    direct: bool,
    next: u64,
    ping: Instant,
    last: Instant,
    failed: bool,
    /// Controls (credit, a half-close, a close) the console had no room for, kept in order and
    /// sent as room comes, so a busy line never strands a transfer or leaves a guest socket open.
    outbox: VecDeque<Zeroizing<Vec<u8>>>,
    /// What the console has said so far, for a report when a wait does not end.
    bytes_in: u64,
    last_line: String,
    loaded: bool,
}

pub(super) struct Channel {
    console: Console,
    id: u64,
    pub(super) generation: u64,
}

fn dimensions(size: PtySize) -> [u16; 4] {
    [size.rows, size.cols, size.pixel_width, size.pixel_height]
}

// Keep Vitrine's own detach sequences out of the byte stream. Even a large
// paste is queued atomically but travels as bounded, newline-delimited frames.
fn frame(id: u64, op: char, data: &[u8]) -> Zeroizing<Vec<u8>> {
    let mut bytes = Zeroizing::new(Vec::new());
    let prefix = format!("#{id}:{op}");
    for chunk in data.chunks(16384) {
        bytes.extend_from_slice(prefix.as_bytes());
        let start = bytes.len();
        bytes.resize(start + chunk.len().div_ceil(3) * 4, 0);
        STANDARD.encode_slice(chunk, &mut bytes[start..]).unwrap();
        bytes.push(b'\n');
    }
    if data.is_empty() {
        bytes.extend_from_slice(prefix.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

impl Console {
    // Reserve the first interactive launch while signing in, or for a
    // standalone shell / minimal guest that cannot host the shared bridge.
    // The reservation expires automatically with its physical PTY.
    pub(super) fn reserve(&self) -> Option<Arc<()>> {
        let mut held = self.held.borrow_mut();
        if held.upgrade().is_some() {
            return None;
        }
        let lease = Arc::new(());
        *held = Arc::downgrade(&lease);
        Some(lease)
    }

    /// The console is held only by this Desktop's own last connection, on its way out: it's free
    /// within `shutdown`'s limits, so what wants it waits rather than hear it's in use.
    pub(super) fn letting_go(&self) -> bool {
        self.closing.borrow().upgrade().is_some()
    }

    /// This console's door to the guest's loopback, made by the first workspace that asks and
    /// shared by the rest, so the pool of page connections is the console's own.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn door(&self, wake: impl Fn() + Send + Sync + 'static) -> crate::door::Door {
        let mut ports = self.ports.borrow_mut();
        let ports = ports.get_or_insert_with(|| {
            let (door, server) = crate::door::pair(wake);
            Ports { door, server }
        });
        self.carries.set(true);
        self.owners.set(self.owners.get() + 1);
        ports.door.clone()
    }

    /// A workspace that held the door lets go of it. The last to do so closes every page
    /// connection on the console: nothing would drain them, and a quiet one would keep its
    /// slot and its threads for as long as the console lasts.
    pub(super) fn release_door(&self) {
        let owners = self.owners.get().saturating_sub(1);
        self.owners.set(owners);
        if owners == 0 {
            let ports = self.ports.borrow_mut().take();
            drop(ports);
        }
    }

    /// Whether the helper on this console said it carries ports, as any workspace on it
    /// may then use them; a sibling's own greeting never says so.
    pub(super) fn carries_ports(&self) -> bool {
        self.carries.get()
    }

    /// Moves what pages and the guest have to say; true while any connection is live.
    fn pump_ports(&self) -> bool {
        let mut ports = self.ports.borrow_mut();
        let Some(ports) = ports.as_mut() else {
            return false;
        };
        ports.server.pump(|port| {
            let wire: Box<dyn crate::door::Wire> = Box::new(self.open_port(port)?);
            Ok(wire)
        })
    }

    pub(super) fn direct(&self) -> bool {
        self.bridge
            .borrow()
            .as_ref()
            .is_some_and(|b| b.direct && !b.failed)
    }

    pub(super) fn active(&self) -> bool {
        self.bridge.borrow().as_ref().is_some_and(|b| !b.failed)
    }

    pub(super) fn start(
        &self,
        pty: Pty,
        size: PtySize,
        direct: bool,
        args: &[String],
    ) -> Result<Channel, String> {
        let generation = pty.generation;
        if self.bridge.borrow().is_some() {
            return Err("Vitrine console already connected".into());
        }
        self.bridge.replace(Some(Bridge {
            pty,
            partial: Vec::new(),
            queues: HashMap::new(),
            ports: HashMap::new(),
            allowance: HashMap::new(),
            over: Default::default(),
            direct,
            next: 1,
            ping: Instant::now(),
            last: Instant::now(),
            failed: false,
            outbox: VecDeque::new(),
            bytes_in: 0,
            last_line: String::new(),
            loaded: false,
        }));
        // A start that fails leaves no bridge behind, so a retry cannot find a console that is
        // not there, and the physical PTY is let go with it.
        let opened = self
            .load_helper()
            .and_then(|()| self.open(generation, size, args));
        if opened.is_err() {
            self.bridge.replace(None);
        }
        opened
    }

    pub(super) fn open(
        &self,
        generation: u64,
        size: PtySize,
        args: &[String],
    ) -> Result<Channel, String> {
        let mut inner = self.bridge.borrow_mut();
        let b = inner
            .as_mut()
            .filter(|b| !b.failed)
            .ok_or("Console disconnected")?;
        let id = b.next;
        b.next += 1;
        let payload = serde_json::to_vec(&(dimensions(size), args)).unwrap();
        b.pty
            .input
            .try_send(frame(id, 'o', &payload))
            .map_err(|_| "Console busy")?;
        b.queues.insert(id, VecDeque::new());
        Ok(Channel {
            console: self.clone(),
            id,
            generation,
        })
    }
}

/// A connection to a port on the guest's own loopback, over the console (#179). It has no PTY:
/// the helper opens a socket for it, and each side says when it has nothing more to send.
pub(super) struct PortChannel {
    console: Console,
    id: u64,
}

impl Console {
    /// Sends the loader the helper proper (`console_main.py`), which it runs in its own
    /// namespace. The typed bootstrap line carries only the loader: a guest's line editor
    /// limits that line, and the console's own framing has no such limit. It goes before
    /// anything else, as the loader reads nothing but it.
    fn load_helper(&self) -> Result<(), String> {
        let frame = helper_frame()?;
        let inner = self.bridge.borrow();
        let b = inner
            .as_ref()
            .ok_or_else(|| "Console disconnected".to_string())?;
        b.pty
            .input
            .try_send(frame)
            .map_err(|_| "Console busy".to_string())?;
        drop(inner);
        if let Some(b) = self.bridge.borrow_mut().as_mut() {
            b.loaded = true;
        }
        Ok(())
    }

    /// What this console is waiting on, in words, for a test that sat too long (#179).
    #[cfg(all(test, feature = "cli-smoke"))]
    pub(super) fn report(&self) -> String {
        match self.bridge.borrow().as_ref() {
            None => "no bridge".into(),
            Some(b) => format!(
                "bridge: failed={} helper sent={} bytes read from the console={} last line seen={:?} \
                 channels={:?} ports={} controls waiting={} ping {:?} ago, last word {:?} ago",
                b.failed,
                b.loaded,
                b.bytes_in,
                b.last_line,
                b.queues
                    .iter()
                    .map(|(id, q)| (*id, q.len()))
                    .collect::<Vec<_>>(),
                b.ports.len(),
                b.outbox.len(),
                b.ping.elapsed(),
                b.last.elapsed(),
            ),
        }
    }

    /// Asks the guest's helper to connect to `port` on its loopback. Only a helper that said
    /// it carries ports (`grid2;`) is asked; the caller checks.
    pub(super) fn open_port(&self, port: u16) -> Result<PortChannel, String> {
        let mut inner = self.bridge.borrow_mut();
        let b = inner
            .as_mut()
            .filter(|b| !b.failed)
            .ok_or("Console disconnected")?;
        let id = b.next;
        b.next += 1;
        let payload = serde_json::to_vec(&serde_json::json!({ "port": port })).unwrap();
        b.pty
            .input
            .try_send(frame(id, 't', &payload))
            .map_err(|_| "Console busy")?;
        b.ports.insert(id, VecDeque::new());
        b.allowance.insert(id, WINDOW);
        Ok(PortChannel {
            console: self.clone(),
            id,
        })
    }
}

/// The frame that carries the helper proper to the loader: `#0:L`, the zlib of
/// `console_main.py`, armoured, on one line. The loader reads one.
fn helper_frame() -> Result<Zeroizing<Vec<u8>>, String> {
    use flate2::{Compression, write::ZlibEncoder};
    use std::io::Write;
    let mut zlib = ZlibEncoder::new(Vec::new(), Compression::best());
    zlib.write_all(include_str!("console_main.py").as_bytes())
        .map_err(|e| e.to_string())?;
    let helper = zlib.finish().map_err(|e| e.to_string())?;
    Ok(frame(0, 'L', &helper))
}

impl crate::door::Wire for PortChannel {
    fn send(&self, op: char, data: &[u8]) -> Result<(), String> {
        let mut inner = self.console.bridge.borrow_mut();
        let b = inner
            .as_mut()
            .filter(|b| !b.failed)
            .ok_or("Console disconnected")?;
        // The credit is a number in decimal, not armoured bytes.
        let bytes = if op == 'a' {
            if let Some(n) = std::str::from_utf8(data)
                .ok()
                .and_then(|n| n.parse::<u64>().ok())
                && let Some(room) = b.allowance.get_mut(&self.id)
            {
                *room += n;
            }
            let mut line = format!("#{}:a", self.id).into_bytes();
            line.extend_from_slice(data);
            line.push(b'\n');
            Zeroizing::new(line)
        } else {
            frame(self.id, op, data)
        };
        if op == 'i' {
            // Bytes the page sent wait in the page's own queue when the console is full: the
            // door holds them and tries again, behind anything that waits ahead.
            if !b.outbox.is_empty() {
                return Err("Console busy".into());
            }
            return b
                .pty
                .input
                .try_send(bytes)
                .map_err(|_| "Console busy".into());
        }
        b.control(bytes);
        Ok(())
    }

    fn read(&self) -> Option<crate::door::Event> {
        let mut inner = self.console.bridge.borrow_mut();
        let b = inner.as_mut()?;
        if let Some(event) = b.ports.get_mut(&self.id)?.pop_front() {
            Some(event)
        } else if b.failed {
            // The console went: every connection on it is lost, never closed.
            Some(crate::door::Event::End(crate::door::End::Lost))
        } else {
            None
        }
    }
}

impl Drop for PortChannel {
    fn drop(&mut self) {
        // A connection that ended on its own has nothing to end; one let go early does.
        let _ = crate::door::Wire::send(self, 'x', &[]);
        if let Some(b) = self.console.bridge.borrow_mut().as_mut() {
            b.ports.remove(&self.id);
            b.allowance.remove(&self.id);
            b.over.remove(&self.id);
        }
    }
}

impl Bridge {
    /// Sends what waited for room, in order, until the console is full again.
    fn flush(&mut self) {
        while let Some(bytes) = self.outbox.pop_front() {
            match self.pty.input.try_send(bytes) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(bytes)) => {
                    self.outbox.push_front(bytes);
                    break;
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.outbox.clear();
                    break;
                }
            }
        }
    }

    /// A control that must not be lost: sent now if nothing waits ahead of it and there is
    /// room, else kept for `flush`. A line that stays full this long has failed.
    fn control(&mut self, bytes: Zeroizing<Vec<u8>>) {
        self.flush();
        if self.outbox.is_empty() {
            match self.pty.input.try_send(bytes) {
                Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => {}
                Err(mpsc::TrySendError::Full(bytes)) => self.outbox.push_back(bytes),
            }
        } else if self.outbox.len() < 4096 {
            self.outbox.push_back(bytes);
        } else {
            self.failed = true;
        }
    }

    fn receive(&mut self, data: &[u8]) -> Option<()> {
        self.bytes_in += data.len() as u64;
        for part in data.split_inclusive(|&b| b == b'\n') {
            if self.partial.len() + part.len() > 32768 {
                return None;
            }
            self.partial.extend_from_slice(part);
            if part.last() != Some(&b'\n') {
                continue;
            }
            let line = std::str::from_utf8(&self.partial).ok()?.trim_end();
            let (id, payload) = line.split_once(':')?;
            self.last_line = line.chars().take(120).collect();
            let id = id.parse::<u64>().ok()?;
            if id == 0 {
                if payload != "p" {
                    return None;
                }
            } else if let Some(queue) = self.ports.get_mut(&id) {
                // A port channel ends in a word, not a number, and says `.` when the guest has
                // nothing more to send. A line this can't read ends the console, as any other.
                let event = if self.over.contains(&id) {
                    None
                } else if payload == "." {
                    Some(crate::door::Event::Finished)
                } else if let Some(word) = payload.strip_prefix('!') {
                    Some(crate::door::Event::End(crate::door::End::word(word)?))
                } else {
                    let bytes = STANDARD.decode(payload).ok()?;
                    let room = self.allowance.entry(id).or_insert(0);
                    if *room < bytes.len() as u64 {
                        // More than it was given: the channel ends as bad, what was held for
                        // the page is dropped with it, and nothing it says after is heard.
                        self.over.insert(id);
                        queue.clear();
                        Some(crate::door::Event::End(crate::door::End::Bad))
                    } else {
                        *room -= bytes.len() as u64;
                        Some(crate::door::Event::Data(bytes))
                    }
                };
                queue.extend(event);
            } else if let Some(queue) = self.queues.get_mut(&id) {
                queue.push_back(if let Some(status) = payload.strip_prefix('!') {
                    Output::Exit(status.parse().ok()?)
                } else {
                    Output::Data(STANDARD.decode(payload).ok()?)
                });
            }
            self.last = Instant::now();
            self.partial.clear();
        }
        Some(())
    }

    fn pump(&mut self, ctx: &Context) {
        if self.failed {
            return;
        }
        self.flush();
        // Drain all tabs, including hidden ones, for up to a share of the frame,
        // as a local terminal does. Apply backpressure to the physical reader if
        // one child produces many small writes.
        let started = Instant::now();
        let mut first = true;
        loop {
            if self.queues.values().any(|q| q.len() >= 128)
                || self.ports.values().any(|q| q.len() >= 128)
                || started.elapsed() > super::DRAIN_BUDGET
            {
                ctx.request_repaint();
                break;
            }
            match self.pty.output.try_recv() {
                Ok(Output::Data(data)) => {
                    if first {
                        first = false;
                        ctx.request_repaint();
                    }
                    if self.receive(&data).is_none() {
                        self.failed = true;
                        break;
                    }
                }
                Ok(Output::Exit(_)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.pty.ended = true;
                    self.failed = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if self.ping.elapsed() >= Duration::from_secs(10) {
            let _ = self.pty.input.try_send(frame(0, 'p', &[]));
            self.ping = Instant::now();
        }
        self.failed |= self.last.elapsed() > Duration::from_secs(60);
        ctx.request_repaint_after(Duration::from_secs(10));
    }
}

impl Channel {
    pub(super) fn pump(&self, ctx: &Context) {
        if let Some(b) = self.console.bridge.borrow_mut().as_mut() {
            b.pump(ctx);
        }
        // Whoever pumps the console moves the pages' bytes too, a shell alone included: a
        // page's events wait in queues the console stops reading at 128, and nothing else
        // would drain them.
        if self.console.pump_ports() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
    }

    pub(super) fn read(&self) -> Result<Output, mpsc::TryRecvError> {
        let mut inner = self.console.bridge.borrow_mut();
        let b = inner.as_mut().unwrap();
        if let Some(output) = b.queues.get_mut(&self.id).unwrap().pop_front() {
            Ok(output)
        } else if b.failed {
            Ok(Output::Exit(-1))
        } else {
            Err(mpsc::TryRecvError::Empty)
        }
    }

    pub(super) fn send(&self, op: char, data: &[u8]) -> Result<(), String> {
        let mut inner = self.console.bridge.borrow_mut();
        let b = inner
            .as_mut()
            .filter(|b| !b.failed)
            .ok_or("Console disconnected")?;
        if op == 'x' {
            // A closed workspace's terminal must end on the guest even when the line is full.
            b.control(frame(self.id, op, data));
            return Ok(());
        }
        b.pty
            .input
            .try_send(frame(self.id, op, data))
            .map_err(|_| "Console busy".into())
    }

    pub(super) fn resize(&self, size: PtySize) -> Result<(), String> {
        self.send('r', &serde_json::to_vec(&dimensions(size)).unwrap())
    }
}

impl Drop for Channel {
    fn drop(&mut self) {
        let _ = self.send('x', &[]);
        let last = {
            let mut inner = self.console.bridge.borrow_mut();
            let b = inner.as_mut().unwrap();
            b.queues.remove(&self.id);
            if b.queues.is_empty() {
                Some(inner.take().unwrap().pty)
            } else {
                None
            }
        };
        if let Some(pty) = last {
            // The door goes with the last workspace on the console, and with it every page
            // connection: dropped with no bridge left, each ends where it stands. Done once
            // the bridge is not borrowed, as their ends look at it.
            self.console.ports.borrow_mut().take();
            self.console.carries.set(false);
            if let Some(lease) = &pty.lease {
                *self.console.closing.borrow_mut() = Arc::downgrade(lease);
            }
            // Restore the guest tty before detaching Vitrine. Never wait for
            // the guest on the UI thread, or kill a sibling's transport.
            thread::spawn(move || shutdown(pty));
        }
    }
}

/// Finds the helper's last word, `0:q` on a line of its own, in what the console says: whole,
/// across reads, and not where another channel's output happens to contain those bytes
/// (channel 10's base64 can begin `0:q`).
#[derive(Default)]
struct QuitScan {
    line: Vec<u8>,
    long: bool,
}

impl QuitScan {
    fn feed(&mut self, data: &[u8]) -> bool {
        for &byte in data {
            if byte == b'\n' {
                let said =
                    !self.long && self.line.strip_suffix(b"\r").unwrap_or(&self.line) == b"0:q";
                self.line.clear();
                self.long = false;
                if said {
                    return true;
                }
            } else if self.line.len() < 8 {
                self.line.push(byte);
            } else {
                self.long = true;
            }
        }
        false
    }
}

/// How long Desktop waits for the helper's last word: longer than the helper's own wait for its
/// writer to drain (5 s), so a slow console is not let go while it is still being restored.
const QUIT_WAIT: Duration = Duration::from_secs(7);

fn shutdown(mut pty: Pty) {
    if pty.ended {
        return;
    }
    // A full input queue waits a little: skipping the quit would leave the tty as the helper
    // had set it.
    let until = Instant::now() + Duration::from_secs(2);
    let mut quit = frame(0, 'q', &[]);
    loop {
        match pty.input.try_send(quit) {
            Ok(()) => break,
            Err(mpsc::TrySendError::Full(back)) if Instant::now() < until => {
                quit = back;
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return,
        }
    }
    let until = Instant::now() + QUIT_WAIT;
    let mut scan = QuitScan::default();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match pty.output.recv_timeout(left) {
            Ok(Output::Data(data)) => {
                if scan.feed(&data) {
                    break;
                }
            }
            Ok(Output::Exit(_)) => {
                pty.ended = true;
                return;
            }
            Err(_) => break,
        }
    }
    // The lease goes with the connection: Vitrine gives one client the console, and the next
    // is told it's in use until this one has ended.
    let _ = pty.killer.kill();
    let until = Instant::now() + Duration::from_secs(1);
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match pty.output.recv_timeout(left) {
            Ok(Output::Data(_)) => {}
            Ok(Output::Exit(_)) => {
                pty.ended = true;
                return;
            }
            Err(_) => return,
        }
    }
}

/// Only the console pump touches the shared PTY. The stream decoder sees just
/// this channel's output. A writer can enqueue a complete armoured line without
/// borrowing the main thread's channel map.
pub(super) struct StreamChannel {
    channel: Channel,
    /// Holds the console's door, which it gives back as it goes.
    door: bool,
    to_reader: Option<mpsc::Sender<Vec<u8>>>,
    pub(super) status: Option<i32>,
    // This channel only runs "attach". The PTY merges stderr into the
    // armoured stream. An OSC failure can precede its first frame.
    pub(super) startup: Vec<u8>,
    /// Part of the marker `cellix attach` prints while its server starts, held until the next
    /// read says whether it was the marker.
    held: Vec<u8>,
}

/// What `cellix attach` prints, with no line ending, while its server takes over a second to
/// start. The channel's child PTY carries that and the armored frames together, so the next
/// armored line would follow the marker on one line and be passed over as not armored: the
/// workspace would never be welcomed. Taken out here, including where a read ends in the
/// middle of it. (A new CLI no longer prints it into an armored stream; this is for the ones
/// already out.)
const PROGRESS: &[u8] = b"\x1b]777;cellix;1;starting\x1b\\";

fn without_progress(held: &mut Vec<u8>, bytes: Vec<u8>) -> Vec<u8> {
    let mut all = std::mem::take(held);
    all.extend(bytes);
    let mut out = Vec::with_capacity(all.len());
    let mut at = 0;
    while at < all.len() {
        let rest = &all[at..];
        if rest.starts_with(PROGRESS) {
            at += PROGRESS.len();
        } else if PROGRESS.starts_with(rest) {
            // The end of this read may be the start of the marker: wait for the next.
            *held = rest.to_vec();
            break;
        } else {
            out.push(all[at]);
            at += 1;
        }
    }
    out
}

struct ChannelReader {
    incoming: mpsc::Receiver<Vec<u8>>,
    part: std::io::Cursor<Vec<u8>>,
}
impl std::io::Read for ChannelReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.part.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            let Ok(part) = self.incoming.recv() else {
                return Ok(0);
            };
            self.part = std::io::Cursor::new(part);
        }
    }
}

struct ChannelWriter {
    id: u64,
    sink: mpsc::SyncSender<Zeroizing<Vec<u8>>>,
}
impl std::io::Write for ChannelWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.sink
            .send(frame(self.id, 'i', buf))
            .map_err(|_| std::io::ErrorKind::BrokenPipe)?;
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for StreamChannel {
    fn drop(&mut self) {
        if self.door {
            self.channel.console.release_door();
        }
    }
}

impl StreamChannel {
    pub(super) fn connect(
        channel: Channel,
        view: &mut crate::cellix_view::CellixView,
        token: Option<&str>,
        ports_of: Option<&str>,
    ) -> Self {
        let sink = channel
            .console
            .bridge
            .borrow()
            .as_ref()
            .unwrap()
            .pty
            .input
            .clone();
        let writer = ChannelWriter {
            id: channel.id,
            sink,
        };
        let (send, incoming) = mpsc::channel();
        let reader = ChannelReader {
            incoming,
            part: std::io::Cursor::default(),
        };
        let link = crate::wire_link::Link::over(
            reader,
            writer,
            channel.generation,
            view.options(true),
            view.waker(),
        );
        // The browser has its way to the guest before the view says hello: the hello says
        // whether this Desktop shows pages, and a server asks only a view that does.
        let door = cfg!(target_os = "macos") && ports_of.is_some();
        // Pages are shown only where the native browser is (macOS), so only there is a view's
        // browser to give the way.
        #[cfg(target_os = "macos")]
        if let Some(machine) = ports_of {
            let door = channel.console.door(view.waker());
            view.browser.attach_console(machine, door);
        }
        view.connect(link, token);
        Self {
            channel,
            door,
            to_reader: Some(send),
            status: None,
            startup: Vec::new(),
            held: Vec::new(),
        }
    }

    pub(super) fn pump(&mut self, ctx: &Context) {
        let Some(reader) = self.to_reader.as_ref() else {
            return;
        };
        self.channel.pump(ctx);
        while let Ok(out) = self.channel.read() {
            match out {
                Output::Data(bytes) => {
                    if self.startup.len() < 128 {
                        self.startup
                            .extend(bytes.iter().take(128 - self.startup.len()));
                    }
                    let bytes = without_progress(&mut self.held, bytes);
                    if !bytes.is_empty() && reader.send(bytes).is_err() {
                        break;
                    }
                }
                Output::Exit(code) => {
                    self.status = Some(code);
                    self.to_reader = None;
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pastes_keep_vitrine_escape_keys_inside_their_own_channel() {
        let paste = b"\r~.\x1dq\x03\x03\x03\n#2:x\n\xff".repeat(3000);
        let wire = frame(17, 'i', &paste);
        let mut decoded = Vec::new();
        for line in wire.split_inclusive(|&b| b == b'\n') {
            assert!(line.len() < 32768);
            let payload = line
                .strip_prefix(b"#17:i")
                .unwrap()
                .strip_suffix(b"\n")
                .unwrap();
            assert!(payload.iter().all(u8::is_ascii_graphic));
            decoded.extend(STANDARD.decode(payload).unwrap());
        }
        assert_eq!(decoded, paste);
    }

    #[test]
    fn only_a_sibling_of_the_same_guest_sees_an_existing_reservation() {
        let linux = Console::default();
        let other_tab = linux.clone();
        let fedora = Console::default();
        let owner = linux.reserve().unwrap();
        assert!(other_tab.reserve().is_none());
        assert!(fedora.reserve().is_some());
        drop(owner);
        assert!(other_tab.reserve().is_some());
    }

    #[test]
    fn the_progress_marker_is_taken_out_of_the_stream_even_where_a_read_ends_inside_it() {
        let line = b"cx1:AAAA\n".to_vec();
        let mut wire = PROGRESS.to_vec();
        wire.extend(&line);
        // Every way to split the read in two gives the armored line whole.
        for cut in 0..=wire.len() {
            let mut held = Vec::new();
            let mut out = without_progress(&mut held, wire[..cut].to_vec());
            out.extend(without_progress(&mut held, wire[cut..].to_vec()));
            assert_eq!(out, line, "cut at {cut}");
            assert!(held.is_empty());
        }
        // Words that only start like it come through, and bytes of other kinds stay put.
        let mut held = Vec::new();
        let mut out = without_progress(&mut held, b"a\x1b]777;cellix;1;".to_vec());
        out.extend(without_progress(&mut held, b"ready\x1b\\b".to_vec()));
        assert_eq!(out, b"a\x1b]777;cellix;1;ready\x1b\\b");
    }

    /// The guest's helper (`console.py`) is Python, so it is tried as it runs: on a pty, against
    /// real sockets on this machine's loopback, by `console_test.py` (#179).
    #[cfg(unix)]
    #[test]
    fn the_console_helper_carries_ports_to_loopback_as_its_own_tests_prove() {
        // Said to the person who runs the tests, not skipped: without python3 the helper's own
        // tests cannot run, and neither can a guest's console.
        let version = std::process::Command::new("python3")
            .arg("--version")
            .output()
            .expect("python3 is needed to run the console helper's own tests");
        assert!(version.status.success());
        let mut child = std::process::Command::new("python3")
            .args(["-I", "-W", "ignore"])
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/terminal/console_test.py"
            ))
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // A limit of its own: a test that stalls fails here instead of holding a guard slot.
        let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let read = |mut pipe: Box<dyn std::io::Read + Send>| {
            std::thread::spawn(move || {
                use std::io::Read;
                let mut text = String::new();
                let _ = pipe.read_to_string(&mut text);
                text
            })
        };
        let (out, err) = (read(Box::new(stdout)), read(Box::new(stderr)));
        let limit = Instant::now() + Duration::from_secs(240);
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break Some(status);
            }
            if Instant::now() >= limit {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let (out, err) = (out.join().unwrap(), err.join().unwrap());
        assert!(
            status.is_some(),
            "the helper's tests stalled for 240 s: {out}{err}"
        );
        assert!(status.unwrap().success(), "{out}{err}");
        assert!(err.contains("OK"), "{out}{err}");
    }

    #[test]
    fn a_port_channel_reads_what_the_guest_says_and_never_fails_the_console_on_its_words() {
        use crate::door::{End, Event, Wire};
        // The console needs a real pty under it, though nothing here is sent through it.
        let mut idle = std::process::Command::new("sleep");
        idle.arg("30");
        let pty = Pty::start(idle, 1, PtySize::default(), false).unwrap();
        let console = Console::default();
        let _terminal = console.start(pty, PtySize::default(), true, &[]).unwrap();
        let port = console.open_port(5173).unwrap();
        let id = port.id;
        let said = |line: String| {
            let mut inner = console.bridge.borrow_mut();
            inner
                .as_mut()
                .unwrap()
                .receive(line.as_bytes())
                .expect("a line the console reads");
        };
        said(format!("{id}:{}\n", STANDARD.encode(b"hello")));
        said(format!("{id}:.\n"));
        said(format!("{id}:!closed\n"));
        assert_eq!(port.read(), Some(Event::Data(b"hello".to_vec())));
        assert_eq!(port.read(), Some(Event::Finished));
        assert_eq!(port.read(), Some(Event::End(End::Closed)));
        assert!(
            console.active(),
            "words on a port channel are not a failure of the console"
        );
        said(format!("{id}:!lost\n"));
        assert_eq!(port.read(), Some(Event::End(End::Lost)));
        // A word the helper doesn't have is a console this one can't read, as any other line is.
        let mut inner = console.bridge.borrow_mut();
        assert!(
            inner
                .as_mut()
                .unwrap()
                .receive(format!("{id}:!what\n").as_bytes())
                .is_none()
        );
    }

    /// The guest is `sh` with `stty raw` on a Unix tty, and its output is read from a file: there
    /// is no such guest under ConPTY, so this runs on macOS and Linux.
    #[cfg(unix)]
    #[test]
    fn a_full_console_keeps_a_half_close_and_a_close_in_order_instead_of_dropping_them() {
        use crate::door::Wire;
        // A guest that reads nothing for a while, then everything, into a file to read back.
        let dir = tempfile::tempdir().unwrap();
        let said = dir.path().join("said");
        let mut slow = std::process::Command::new("sh");
        slow.args([
            "-c",
            &format!("stty raw -echo; sleep 3; cat > '{}'", said.display()),
        ]);
        let pty = Pty::start(slow, 1, PtySize::default(), false).unwrap();
        // The guest's tty is raw before the console writes a long line to it.
        thread::sleep(Duration::from_millis(500));
        let console = Console::default();
        let _terminal = console.start(pty, PtySize::default(), true, &[]).unwrap();
        let port = console.open_port(5173).unwrap();
        let chunk = vec![7u8; 4096];
        let mut sent = 0;
        while port.send('i', &chunk).is_ok() {
            sent += 1;
            assert!(sent < 100_000, "the console never filled");
        }
        port.send('e', &[])
            .expect("a half-close is kept, not refused");
        // The writer frees a slot now and then; controls keep coming until some wait.
        for _ in 0..1000 {
            port.send('a', b"4096")
                .expect("credit is kept, not refused");
        }
        port.send('x', &[]).expect("a close is kept, not refused");
        let waiting = console.bridge.borrow().as_ref().unwrap().outbox.len();
        assert!(waiting >= 1, "{waiting} kept");
        assert!(
            port.send('i', &chunk).is_err(),
            "bytes wait behind what is kept, so nothing overtakes it"
        );
        let until = Instant::now() + Duration::from_secs(30);
        while !console.bridge.borrow().as_ref().unwrap().outbox.is_empty() {
            console.bridge.borrow_mut().as_mut().unwrap().flush();
            assert!(Instant::now() < until, "what was kept never went");
            thread::sleep(Duration::from_millis(20));
        }
        // What the guest was given, in the order it was given: every byte, then the
        // half-close, then the credits, then the close.
        let prefix = format!("#{}:", port.id);
        let ops = loop {
            let text = std::fs::read_to_string(&said).unwrap_or_default();
            let ops: String = text
                .lines()
                .filter_map(|l| l.strip_prefix(prefix.as_str()))
                .filter_map(|l| l.chars().next())
                .collect();
            if ops.ends_with('x') {
                break ops;
            }
            assert!(
                Instant::now() < until,
                "the guest never heard the close: {} ops",
                ops.len()
            );
            thread::sleep(Duration::from_millis(50));
        };
        let tail: String = ["e", &"a".repeat(1000), "x"].concat();
        assert!(
            ops.ends_with(&tail),
            "the controls came out of order: {:?}",
            &ops[ops.len().saturating_sub(40)..]
        );
        // The open, every chunk, then the controls.
        assert_eq!(
            ops.len(),
            1 + sent + tail.len(),
            "{} ops for {sent} chunks",
            ops.len()
        );
        assert!(ops.starts_with('t') && ops[1..=sent].chars().all(|c| c == 'i'));
    }

    /// The child is `true` and `sleep`, and its end is read from the Unix pty's own exit: neither
    /// program is there under ConPTY, so this runs on macOS and Linux.
    #[cfg(unix)]
    #[test]
    fn a_console_whose_start_fails_leaves_no_bridge_and_lets_a_retry_start() {
        let console = Console::default();
        // A child that is gone, and a writer that has ended with it. What a write to a terminal
        // whose child has gone does is the system's to say (macOS answers EIO, so its writer
        // ends; Linux takes the bytes, so it does not), so the test does not wait on it: it sees
        // the child end by its own exit, then ends the writer by dropping what it reads from.
        let gone = std::process::Command::new("true");
        let mut pty = Pty::start(gone, 1, PtySize::default(), false).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            match pty.output.recv_timeout(Duration::from_millis(50)) {
                Ok(Output::Exit(_)) => break,
                Ok(_) => {}
                Err(_) => assert!(Instant::now() < until, "the child never ended"),
            }
        }
        let (input, writer) = mpsc::sync_channel::<Zeroizing<Vec<u8>>>(1);
        drop(writer);
        pty.input = input;
        assert!(console.start(pty, PtySize::default(), true, &[]).is_err());
        assert!(!console.active(), "a failed start is no console");
        let mut idle = std::process::Command::new("sleep");
        idle.arg("30");
        let pty = Pty::start(idle, 2, PtySize::default(), false).unwrap();
        assert!(console.start(pty, PtySize::default(), true, &[]).is_ok());
    }

    #[test]
    fn a_helper_that_sends_past_its_credit_is_ended_as_bad_and_what_is_held_stays_bounded() {
        use crate::door::{End, Event, Wire};
        let mut idle = std::process::Command::new("sleep");
        idle.arg("30");
        let pty = Pty::start(idle, 1, PtySize::default(), false).unwrap();
        let console = Console::default();
        let _terminal = console.start(pty, PtySize::default(), true, &[]).unwrap();
        let port = console.open_port(5173).unwrap();
        let id = port.id;
        let said = |line: String| {
            let mut inner = console.bridge.borrow_mut();
            inner
                .as_mut()
                .unwrap()
                .receive(line.as_bytes())
                .expect("a line the console reads");
        };
        // 300 KB with no credit given: the window's worth is kept, then it is Bad.
        let chunk = STANDARD.encode(vec![1u8; 16384]);
        for _ in 0..19 {
            said(format!("{id}:{chunk}\n"));
        }
        let mut held = 0;
        let mut events = Vec::new();
        while let Some(event) = port.read() {
            if let Event::Data(bytes) = &event {
                held += bytes.len() as u64;
            }
            events.push(event);
        }
        assert_eq!(
            events.last(),
            Some(&Event::End(End::Bad)),
            "it ends as bad, and nothing it says after is heard"
        );
        assert_eq!(
            events.iter().filter(|e| matches!(e, Event::End(_))).count(),
            1
        );
        assert!(held <= WINDOW, "{held} bytes kept");
        // Credit sent for an ended channel opens nothing: the next chunk is still ignored.
        let _ = port.send('a', b"16384");
        said(format!("{id}:{chunk}\n"));
        assert_eq!(port.read(), None, "nothing is heard after the end");
        assert!(
            console.active(),
            "one port's helper is not the whole console"
        );
        // Credit given opens the window again, for a channel that is not ended.
        let port = console.open_port(5174).unwrap();
        let id = port.id;
        let said = |line: String| {
            let mut inner = console.bridge.borrow_mut();
            inner.as_mut().unwrap().receive(line.as_bytes()).unwrap();
        };
        for _ in 0..16 {
            said(format!("{id}:{chunk}\n"));
        }
        while port.read().is_some() {}
        port.send('a', b"16384").unwrap();
        said(format!("{id}:{chunk}\n"));
        assert!(
            matches!(port.read(), Some(Event::Data(_))),
            "credit was given"
        );
        said(format!("{id}:{chunk}\n"));
        assert_eq!(port.read(), Some(Event::End(End::Bad)), "and used up again");
    }

    #[test]
    fn desktops_window_is_the_helpers_and_the_helper_fits_its_one_line() {
        let helper = include_str!("console_main.py");
        let window = helper
            .lines()
            .find_map(|l| l.strip_prefix("WINDOW = "))
            .expect("the helper names its window")
            .trim();
        assert_eq!(window, WINDOW.to_string());
        // The loader reads one `#0:L` line: the helper must fit it (16384 bytes).
        let frame = helper_frame().unwrap();
        assert!(
            frame.len() < 16384,
            "the helper's frame is {} bytes",
            frame.len()
        );
    }

    #[test]
    fn a_second_workspace_on_the_same_console_gets_the_same_door_and_pool() {
        let console = Console::default();
        assert!(!console.carries_ports());
        let first = console.door(|| {});
        let sibling = console.clone();
        assert!(
            sibling.carries_ports(),
            "a sibling knows without a greeting"
        );
        let second = sibling.door(|| {});
        // One pool of slots: what the first takes, the second no longer has.
        let held: Vec<_> = (0..crate::door::MAX_CONNECTIONS)
            .map(|_| first.admit().expect("room"))
            .collect();
        assert!(second.admit().is_none(), "the pool is the console's");
        drop(held);
        assert!(second.admit().is_some());
    }

    /// The Hello that goes down the console, decoded from the bytes the guest receives: not a
    /// flag the view keeps. A Desktop that shows pages must say so there, or the server never
    /// sends it one.
    #[cfg(unix)]
    #[test]
    #[cfg_attr(
        not(target_os = "macos"),
        ignore = "the Hello's browser capability is macOS's"
    )]
    fn the_hello_that_reaches_the_guest_says_this_desktop_shows_pages() {
        #[cfg(target_os = "macos")]
        {
            let dir = tempfile::tempdir().unwrap();
            let said = dir.path().join("said");
            let mut guest = std::process::Command::new("sh");
            let ready = dir.path().join("ready");
            // Raw first: the helper's loader is one line of thousands of bytes, more than a
            // terminal in line mode keeps.
            guest.args([
                "-c",
                &format!(
                    "stty raw -echo; : > '{}'; cat > '{}'",
                    ready.display(),
                    said.display()
                ),
            ]);
            let pty = Pty::start(guest, 1, PtySize::default(), false).unwrap();
            let until = Instant::now() + Duration::from_secs(20);
            while !ready.exists() {
                assert!(Instant::now() < until, "the guest never went raw");
                thread::sleep(Duration::from_millis(20));
            }
            let console = Console::default();
            let channel = console.start(pty, PtySize::default(), true, &[]).unwrap();
            let id = channel.id;
            let mut view = crate::cellix_view::CellixView::new(Some("dark".into()), true);
            let mut stream = StreamChannel::connect(channel, &mut view, None, Some("Linux"));
            let ctx = egui::Context::default();
            let prefix = format!("#{id}:i");
            let until = Instant::now() + Duration::from_secs(20);
            let hello = loop {
                // The channel hands the view's writes to the console as it is pumped.
                stream.pump(&ctx);
                let text = std::fs::read_to_string(&said).unwrap_or_default();
                let sent: Vec<u8> = text
                    .lines()
                    .filter_map(|line| line.strip_prefix(prefix.as_str()))
                    .filter_map(|body| STANDARD.decode(body.trim()).ok())
                    .flatten()
                    .collect();
                // What the console carries is the stream's armored lines, one frame each.
                let wire: Vec<u8> = sent
                    .split(|b| *b == b'\n')
                    .filter_map(|line| {
                        let line = line.strip_suffix(b"\r").unwrap_or(line);
                        cellix_wire::armor::unwrap(line)
                    })
                    .flatten()
                    .collect();
                if let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(&mut &wire[..])
                    && let Ok(cellix_wire::ClientMsg::Hello(hello)) =
                        cellix_wire::decode::<cellix_wire::ClientMsg>(&bytes)
                {
                    break hello;
                }
                assert!(
                    Instant::now() < until,
                    "no hello reached the guest; its lines began {:?}",
                    text.lines()
                        .map(|l| l.chars().take(24).collect::<String>())
                        .collect::<Vec<_>>()
                );
                thread::sleep(Duration::from_millis(50));
            };
            assert!(
                hello.caps.browser,
                "the server hears a Desktop that shows pages"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_quit_is_a_whole_line_of_channel_zero_and_another_channels_bytes_are_not_it() {
        // Channel 10's output begins with base64 that reads 0:q once the channel number is
        // taken in: "10:qg==" holds the bytes 0:q.
        let mut scan = QuitScan::default();
        assert!(!scan.feed(b"10:qg==\n"));
        assert!(!scan.feed(b"x0:q\n"));
        assert!(!scan.feed(b"0:qq\n"));
        // Whole, wherever the reads end.
        let wire = b"2:AAAA\n0:q\n";
        for cut in 0..=wire.len() {
            let mut scan = QuitScan::default();
            let first = scan.feed(&wire[..cut]);
            assert!(first || scan.feed(&wire[cut..]), "cut at {cut}");
        }
        let mut scan = QuitScan::default();
        assert!(scan.feed(b"0:q\r\n"));
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_alone_drains_a_page_and_the_last_workspace_to_go_closes_its_connections() {
        let dir = tempfile::tempdir().unwrap();
        let (said, ready) = (dir.path().join("said"), dir.path().join("ready"));
        let mut guest = std::process::Command::new("sh");
        guest.args([
            "-c",
            &format!(
                "stty raw -echo; : > '{}'; cat > '{}'",
                ready.display(),
                said.display()
            ),
        ]);
        let pty = Pty::start(guest, 1, PtySize::default(), false).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        while !ready.exists() {
            assert!(Instant::now() < until, "the guest never went raw");
            thread::sleep(Duration::from_millis(20));
        }
        let console = Console::default();
        let shell = console.start(pty, PtySize::default(), true, &[]).unwrap();
        let ctx = egui::Context::default();
        let (first, second) = (console.door(|| {}), console.door(|| {}));
        // A page asks for a port: only the shell's own pump is running.
        let dialer = {
            let door = first.clone();
            thread::spawn(move || door.dial(5173))
        };
        let until = Instant::now() + Duration::from_secs(20);
        while !dialer.is_finished() {
            shell.pump(&ctx);
            assert!(
                Instant::now() < until,
                "a shell's pump never opened the page"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let line = dialer.join().unwrap().expect("a line");
        let port = {
            let inner = console.bridge.borrow();
            *inner.as_ref().unwrap().ports.keys().next().expect("a port")
        };
        // Far more small chunks than the console's 128: all reach the page, and the shell's
        // own output is heard in the middle of them.
        let chunk = STANDARD.encode([7u8; 100]);
        let mut got = 0;
        for i in 0..400 {
            console
                .bridge
                .borrow_mut()
                .as_mut()
                .unwrap()
                .receive(format!("{port}:{chunk}\n").as_bytes())
                .unwrap();
            if i % 100 == 0 {
                let word = STANDARD.encode(b"echo");
                console
                    .bridge
                    .borrow_mut()
                    .as_mut()
                    .unwrap()
                    .receive(format!("{}:{word}\n", shell.id).as_bytes())
                    .unwrap();
            }
            shell.pump(&ctx);
            while let Ok(crate::door::Event::Data(bytes)) = line.events.try_recv() {
                got += bytes.len();
            }
        }
        let until = Instant::now() + Duration::from_secs(20);
        while got < 40_000 {
            shell.pump(&ctx);
            while let Ok(crate::door::Event::Data(bytes)) = line.events.try_recv() {
                got += bytes.len();
            }
            assert!(Instant::now() < until, "only {got} bytes reached the page");
            thread::sleep(Duration::from_millis(10));
        }
        let mut heard = Vec::new();
        while let Ok(Output::Data(bytes)) = shell.read() {
            heard.extend(bytes);
        }
        assert_eq!(heard.len(), 16, "the shell heard its four echoes");
        // One of two workspaces goes: the door stays. The last one goes: the page ends and the
        // slot is back.
        console.release_door();
        assert!(first.open() && second.open());
        console.release_door();
        let until = Instant::now() + Duration::from_secs(10);
        while line.events.try_recv().is_ok() {}
        assert!(!first.open(), "the door closed with its last owner");
        assert!(console.ports.borrow().is_none());
        assert!(
            console.bridge.borrow().as_ref().unwrap().ports.is_empty(),
            "no page channel is left on the console"
        );
        // The console is still the shell's.
        assert!(console.active());
        let text = loop {
            let text = std::fs::read_to_string(&said).unwrap_or_default();
            if text.lines().any(|l| l.starts_with(&format!("#{port}:x"))) {
                break text;
            }
            assert!(
                Instant::now() < until,
                "the helper was never told: {text:?}"
            );
            thread::sleep(Duration::from_millis(50));
        };
        assert!(text.contains(&format!("#{port}:x")));
        drop(shell);
    }
}
