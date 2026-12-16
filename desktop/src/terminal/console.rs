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
}

struct Bridge {
    pty: Pty,
    partial: Vec<u8>,
    queues: HashMap<u64, VecDeque<Output>>,
    direct: bool,
    next: u64,
    ping: Instant,
    last: Instant,
    failed: bool,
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
            direct,
            next: 1,
            ping: Instant::now(),
            last: Instant::now(),
            failed: false,
        }));
        self.open(generation, size, args)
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

impl Bridge {
    fn receive(&mut self, data: &[u8]) -> Option<()> {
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
            let id = id.parse::<u64>().ok()?;
            if id == 0 {
                if payload != "p" {
                    return None;
                }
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
        // Drain all tabs, including hidden ones, for up to a share of the frame,
        // as a local terminal does. Apply backpressure to the physical reader if
        // one child produces many small writes.
        let started = Instant::now();
        let mut first = true;
        loop {
            if self.queues.values().any(|q| q.len() >= 128)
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
        let inner = self.console.bridge.borrow();
        let b = inner
            .as_ref()
            .filter(|b| !b.failed)
            .ok_or("Console disconnected")?;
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
        let mut inner = self.console.bridge.borrow_mut();
        let b = inner.as_mut().unwrap();
        b.queues.remove(&self.id);
        if b.queues.is_empty() {
            let pty = inner.take().unwrap().pty;
            // Restore the guest tty before detaching Vitrine. Never wait for
            // the guest on the UI thread, or kill a sibling's transport.
            thread::spawn(move || shutdown(pty));
        }
    }
}

fn shutdown(mut pty: Pty) {
    if pty.ended || pty.input.try_send(frame(0, 'q', &[])).is_err() {
        return;
    }
    let until = Instant::now() + Duration::from_secs(2);
    let mut matched = 0;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match pty.output.recv_timeout(left) {
            Ok(Output::Data(data)) => {
                for byte in data {
                    if byte == b"0:q"[matched] {
                        matched += 1;
                        if matched == 3 {
                            return;
                        }
                    } else {
                        matched = usize::from(byte == b'0');
                    }
                }
            }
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
    to_reader: Option<mpsc::Sender<Vec<u8>>>,
    pub(super) status: Option<i32>,
    // This channel only runs "attach". The PTY merges stderr into the
    // armoured stream. An OSC failure can precede its first frame.
    pub(super) startup: Vec<u8>,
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

impl StreamChannel {
    pub(super) fn connect(
        channel: Channel,
        view: &mut crate::cellix_view::CellixView,
        token: Option<&str>,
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
        view.connect(link, token);
        Self {
            channel,
            to_reader: Some(send),
            status: None,
            startup: Vec::new(),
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
                    if reader.send(bytes).is_err() {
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
}
