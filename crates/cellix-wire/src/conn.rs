//! Connections: a `Pipe` in memory, for the server and a client in one process and for
//! tests, and a `Stream` over a socket or a child's stdio. Both go through the real codec.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::marker::PhantomData;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::writer::{Queued, Room, Shut, Writers};
use crate::{ClientConn, Conn, Decoder, Encoder, Incoming, Message, ServerConn, write_bytes};

/// Reads the message a frame holds, and the bytes after it if it wants them. A message this
/// side can't read stands as `Unknown`.
fn next_message<In: Message>(r: &mut impl Read, decoder: &mut Decoder) -> io::Result<In> {
    loop {
        let payload = match decoder.read(r)? {
            Incoming::Msg(payload) => payload,
            // Bytes no header asked for: passed over.
            Incoming::Bytes(_) => continue,
        };
        let mut msg: In = crate::decode(&payload).unwrap_or_else(|_| In::unknown());
        if msg.wants_bytes() {
            match decoder.read(r)? {
                Incoming::Bytes(bytes) => msg.attach(bytes),
                Incoming::Msg(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a header's bytes didn't follow it",
                    ));
                }
            }
        }
        return Ok(msg);
    }
}

/// `msg` as it's written, and the bytes that go after it.
fn encoded<Out: Message>(msg: &Out, deflate: bool, encoder: &mut Encoder) -> io::Result<Vec<u8>> {
    let packed = deflate.then(|| msg.packed()).flatten();
    let msg = packed.as_ref().unwrap_or(msg);
    let mut out = Vec::new();
    encoder.write(&mut out, msg, deflate)?;
    if let Some(bytes) = msg.trailing() {
        write_bytes(&mut out, bytes)?;
    }
    Ok(out)
}

/// What became of a message that was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Went {
    /// Not written yet.
    Waiting,
    /// All its bytes were given to the connection, though it may have failed since.
    Written,
    /// It surely didn't go whole, or one before it didn't: from the first that fails on, none is
    /// said to have been written, though after one that couldn't be made into bytes, as a paste
    /// that's too large, the others are still sent.
    Failed,
}

/// What becomes of a message, for whoever sent it to ask. It outlives the connection.
#[derive(Clone, Debug)]
pub struct Receipt(Arc<Mutex<(Went, bool)>>);

impl Receipt {
    pub fn new(went: Went) -> Self {
        Self(Arc::new(Mutex::new((went, false))))
    }

    pub fn went(&self) -> Went {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    /// Has whoever sent it woken as it's settled. Asked after this, `went` misses nothing.
    pub fn watch(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1 = true;
    }

    /// Says what became of it, and gives whether someone is to be woken for it. What's settled
    /// stays so.
    pub fn settle(&self, went: Went) -> bool {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if now.0 != Went::Waiting {
            return false;
        }
        now.0 = went;
        now.1
    }
}

/// One direction of a pipe: what's been written and not yet read.
#[derive(Default)]
struct Half {
    bytes: Vec<u8>,
    /// How much of `bytes` has been read.
    at: usize,
    writer_gone: bool,
    reader_gone: bool,
}

/// One end of a pipe.
struct PipeEnd<Out, In> {
    out: Arc<Mutex<Half>>,
    inp: Arc<Mutex<Half>>,
    deflate: bool,
    encoder: Encoder,
    decoder: Decoder,
    /// What became of the last message sent: Written until one fails, and Failed from then on.
    last: Went,
    kinds: PhantomData<fn(Out) -> In>,
}

impl<Out, In> PipeEnd<Out, In> {
    fn give(&mut self, bytes: io::Result<Vec<u8>>) -> io::Result<()> {
        let so_far = std::mem::replace(&mut self.last, Went::Failed);
        let bytes = bytes?;
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        if out.reader_gone {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        out.bytes.extend_from_slice(&bytes);
        self.last = so_far;
        Ok(())
    }
}

impl<Out: Message, In: Message> Conn<Out, In> for PipeEnd<Out, In> {
    fn set_deflate(&mut self, deflate: bool) {
        self.deflate = deflate;
    }

    fn enable_grid_history(&mut self) {
        self.encoder.enable_grid_history();
    }

    fn send(&mut self, msg: &Out) -> io::Result<()> {
        let bytes = encoded(msg, self.deflate, &mut self.encoder);
        self.give(bytes)
    }

    fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut out = Vec::new();
        let written = write_bytes(&mut out, bytes);
        self.give(written.map(|_| out))
    }

    fn receipt(&self) -> Receipt {
        Receipt::new(self.last)
    }

    fn try_recv(&mut self) -> Option<In> {
        let mut inp = self.inp.lock().unwrap_or_else(|e| e.into_inner());
        let at = inp.at;
        let mut rest = &inp.bytes[at..];
        let before = rest.len();
        // Whole frames only are ever written, so what doesn't read is nothing yet.
        let msg = next_message::<In>(&mut rest, &mut self.decoder).ok()?;
        inp.at += before - rest.len();
        if inp.at == inp.bytes.len() {
            inp.bytes.clear();
            inp.at = 0;
        }
        Some(msg)
    }

    fn closed(&self) -> bool {
        let inp = self.inp.lock().unwrap_or_else(|e| e.into_inner());
        inp.writer_gone && inp.at == inp.bytes.len()
    }

    fn gone(&self) -> bool {
        let inp = self.inp.lock().unwrap_or_else(|e| e.into_inner());
        inp.writer_gone
    }
}

impl<Out, In> Drop for PipeEnd<Out, In> {
    fn drop(&mut self) {
        self.out
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .writer_gone = true;
        self.inp
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reader_gone = true;
    }
}

/// A connection in memory: the server and a client in one process, every message encoded
/// and decoded as on a socket.
pub struct Pipe;

impl Pipe {
    /// The server's end and the client's, as on a local link.
    pub fn pair() -> (ServerConn, ClientConn) {
        Self::pair_deflating(false)
    }

    /// The same, deflating long messages as a remote link does.
    pub fn pair_deflating(deflate: bool) -> (ServerConn, ClientConn) {
        let down = Arc::new(Mutex::new(Half::default()));
        let up = Arc::new(Mutex::new(Half::default()));
        let server = PipeEnd {
            out: down.clone(),
            inp: up.clone(),
            deflate,
            encoder: Encoder::default(),
            decoder: Decoder::default(),
            last: Went::Written,
            kinds: PhantomData,
        };
        let client = PipeEnd {
            out: up,
            inp: down,
            deflate,
            encoder: Encoder::default(),
            decoder: Decoder::default(),
            last: Went::Written,
            kinds: PhantomData,
        };
        (Box::new(server), Box::new(client))
    }
}

/// How a stream is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamOptions {
    /// Deflate messages of `frame::DEFLATE_FROM` bytes or more: on a remote link.
    pub deflate: bool,
    /// Each frame as one line of base64 (`armor`), both ways: on a terminal's console.
    pub armor: bool,
}

/// A connection over a byte stream: a socket's two halves, or a child's stdout and stdin.
/// A thread reads and decodes; `try_recv` takes what it has read.
pub struct Stream<Out: Message, In> {
    writer: Outgoing<Out>,
    messages: Receiver<Option<In>>,
    ended: bool,
    /// Set by the reading thread as the stream ends, ahead of what waits in `messages`.
    gone: Arc<std::sync::atomic::AtomicBool>,
    options: StreamOptions,
    encoder: Encoder,
    /// A write failed, half a message or not: nothing more is written, which the other end
    /// couldn't read, and which would wait as long again (#411).
    broken: bool,
    /// What becomes of the last message sent. From the first that fails on, it's Failed.
    last: Receipt,
}

/// How a stream's messages go out.
enum Outgoing<Out: Message> {
    /// Written as they're sent, by whoever sends.
    Here(Box<dyn Write + Send>),
    /// Handed to a writer of its own.
    Queued(Queued<Out>),
}

/// What's to go out: a message, or a frame's bytes as they are.
enum Given<'a, Out> {
    Msg(&'a Out),
    Frame(Vec<u8>),
}

impl<Out: Message, In> Stream<Out, In> {
    fn give(&mut self, given: Given<'_, Out>) -> io::Result<()> {
        let so_far = std::mem::replace(&mut self.last, Receipt::new(Went::Failed));
        if self.broken {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let deflate = self.options.deflate;
        match &mut self.writer {
            Outgoing::Queued(queued) => {
                let receipt = match given {
                    Given::Msg(msg) => {
                        queued.send(msg, deflate, || encoded(msg, deflate, &mut self.encoder))
                    }
                    Given::Frame(bytes) => queued.send_bytes(bytes),
                }?;
                if so_far.went() != Went::Failed {
                    self.last = receipt;
                }
            }
            Outgoing::Here(writer) => {
                let bytes = match given {
                    Given::Msg(msg) => encoded(msg, deflate, &mut self.encoder)?,
                    Given::Frame(bytes) => bytes,
                };
                self.broken = true;
                writer.write_all(&bytes)?;
                self.last = so_far;
                writer.flush()?;
                self.broken = false;
            }
        }
        Ok(())
    }
}

impl<Out: Message, In: Message> Stream<Out, In> {
    pub fn new(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        options: StreamOptions,
    ) -> Self {
        Self::waking(reader, writer, options, || {})
    }

    /// The same, calling `wake` from the reading thread after each message comes and when
    /// the stream ends, for a loop that sleeps until there's something to do.
    pub fn waking(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        options: StreamOptions,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let writer: Box<dyn Write + Send> = if options.armor {
            Box::new(armor::Writer::new(writer))
        } else {
            Box::new(writer)
        };
        Self::over(reader, Outgoing::Here(writer), options, wake)
    }

    /// The same, with a writer of its own (`writer`): sending never waits for the other end.
    /// `shut` closes the connection both ways, and `wake` is called too as there's room again,
    /// as what someone watches is settled, and as it fails. Once this is let go of, what's owed
    /// is still written, for a while. None where the process ends and has counted its `writers`.
    pub fn queued(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
        shut: Shut,
        room: Room,
        writers: &Writers,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        let wake = Arc::new(wake);
        let its = wake.clone();
        let queued = Queued::start(Box::new(writer), shut, room, writers, move || its())?;
        let options = StreamOptions::default();
        let out = Outgoing::Queued(queued);
        Some(Self::over(reader, out, options, move || wake()))
    }

    fn over(
        reader: impl Read + Send + 'static,
        writer: Outgoing<Out>,
        options: StreamOptions,
        wake: impl Fn() + Send + 'static,
    ) -> Self {
        let (sender, messages) = mpsc::channel();
        let armored = options.armor;
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let goes = gone.clone();
        std::thread::spawn(move || {
            let mut reader: Box<dyn Read> = if armored {
                Box::new(armor::Reader::new(BufReader::new(reader)))
            } else {
                Box::new(BufReader::new(reader))
            };
            let mut decoder = Decoder::default();
            while let Ok(msg) = next_message::<In>(&mut reader, &mut decoder) {
                if sender.send(Some(msg)).is_err() {
                    return;
                }
                wake();
            }
            goes.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = sender.send(None);
            wake();
        });
        Self {
            writer,
            messages,
            ended: false,
            gone,
            options,
            encoder: Encoder::default(),
            broken: false,
            last: Receipt::new(Went::Written),
        }
    }

    /// Deflates long messages from the next one on, or stops: a server learns a client's
    /// link is remote only from its `Hello`.
    pub fn set_deflate(&mut self, deflate: bool) {
        self.options.deflate = deflate;
    }

    /// Waits up to `wait` for the next message: for the handshake.
    pub fn recv_timeout(&mut self, wait: Duration) -> Option<In> {
        if self.ended {
            return None;
        }
        match self.messages.recv_timeout(wait) {
            Ok(Some(msg)) => Some(msg),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                self.ended = true;
                None
            }
            Err(RecvTimeoutError::Timeout) => None,
        }
    }
}

impl<Out: Message, In: Message> Conn<Out, In> for Stream<Out, In> {
    fn set_deflate(&mut self, deflate: bool) {
        Stream::set_deflate(self, deflate);
    }

    fn enable_grid_history(&mut self) {
        self.encoder.enable_grid_history();
    }

    fn send(&mut self, msg: &Out) -> io::Result<()> {
        self.give(Given::Msg(msg))
    }

    fn send_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut out = Vec::new();
        if let Err(e) = write_bytes(&mut out, bytes) {
            self.last = Receipt::new(Went::Failed);
            return Err(e);
        }
        self.give(Given::Frame(out))
    }

    fn receipt(&self) -> Receipt {
        self.last.clone()
    }

    fn behind(&self) -> bool {
        matches!(&self.writer, Outgoing::Queued(queued) if queued.behind())
    }

    fn over(&self, more: usize) -> bool {
        matches!(&self.writer, Outgoing::Queued(queued) if queued.over(more))
    }

    fn try_recv(&mut self) -> Option<In> {
        if self.ended {
            return None;
        }
        match self.messages.try_recv() {
            Ok(Some(msg)) => Some(msg),
            Ok(None) | Err(TryRecvError::Disconnected) => {
                self.ended = true;
                None
            }
            Err(TryRecvError::Empty) => None,
        }
    }

    fn closed(&self) -> bool {
        self.ended
    }

    fn gone(&self) -> bool {
        self.ended
            || self.gone.load(std::sync::atomic::Ordering::SeqCst)
            || matches!(&self.writer, Outgoing::Queued(queued) if queued.failed())
    }
}

/// Frames as lines of text, for a terminal's console (Vitrine's): each frame is one line,
/// `PREFIX` and its bytes in base64, a third larger and never mistaken for a control
/// sequence. Lines without the prefix, such as a shell's own words before the stream starts,
/// are passed over.
pub mod armor {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;

    /// What every armored line starts with.
    pub const PREFIX: &str = "cx1:";

    /// One frame's bytes as a line.
    pub fn wrap(frame: &[u8]) -> Vec<u8> {
        let mut line = PREFIX.as_bytes().to_vec();
        line.extend(STANDARD.encode(frame).as_bytes());
        line.push(b'\n');
        line
    }

    /// The frame's bytes a line holds, or none where it isn't an armored line.
    pub fn unwrap(line: &[u8]) -> Option<Vec<u8>> {
        let line = line.trim_ascii();
        let body = line.strip_prefix(PREFIX.as_bytes())?;
        STANDARD.decode(body).ok()
    }

    /// Writes each `write` it's given as one line: give it whole frames, as `write_frame` does.
    pub struct Writer<W> {
        inner: W,
    }

    impl<W: Write> Writer<W> {
        pub fn new(inner: W) -> Self {
            Self { inner }
        }
    }

    impl<W: Write> Write for Writer<W> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.inner.write_all(&wrap(buf))?;
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    /// Reads the frames' bytes armored lines hold, as if they had come plain.
    pub struct Reader<R> {
        inner: R,
        held: Vec<u8>,
        at: usize,
    }

    impl<R: BufRead> Reader<R> {
        pub fn new(inner: R) -> Self {
            Self {
                inner,
                held: Vec::new(),
                at: 0,
            }
        }
    }

    impl<R: BufRead> Read for Reader<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            while self.at == self.held.len() {
                let mut line = Vec::new();
                if self.inner.read_until(b'\n', &mut line)? == 0 {
                    return Ok(0);
                }
                if let Some(bytes) = unwrap(&line) {
                    self.held = bytes;
                    self.at = 0;
                }
            }
            let n = buf.len().min(self.held.len() - self.at);
            buf[..n].copy_from_slice(&self.held[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
    }
}
