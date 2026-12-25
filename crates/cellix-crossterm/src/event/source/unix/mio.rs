use std::{collections::VecDeque, io, time::Duration};

use mio::{unix::SourceFd, Events, Interest, Poll, Token};
use signal_hook_mio::v1_0::Signals;

#[cfg(feature = "event-stream")]
use crate::event::sys::Waker;
use crate::event::{
    source::EventSource,
    sys::unix::parse::{parse_event, report_goes_on},
    timeout::PollTimeout,
    Event, InternalEvent, KeyEventState,
};
use crate::terminal::sys::file_descriptor::{tty_fd, FileDesc};

// Tokens to identify file descriptor
const TTY_TOKEN: Token = Token(0);
const SIGNAL_TOKEN: Token = Token(1);
#[cfg(feature = "event-stream")]
const WAKE_TOKEN: Token = Token(2);

// I (@zrzka) wasn't able to read more than 1_022 bytes when testing
// reading on macOS/Linux -> we don't need bigger buffer and 1k of bytes
// is enough.
const TTY_BUFFER_SIZE: usize = 1_024;

pub(crate) struct UnixInternalEventSource {
    poll: Poll,
    events: Events,
    parser: Parser,
    tty_buffer: [u8; TTY_BUFFER_SIZE],
    tty_fd: FileDesc<'static>,
    signals: Signals,
    #[cfg(feature = "event-stream")]
    waker: Waker,
}

impl UnixInternalEventSource {
    pub fn new() -> io::Result<Self> {
        UnixInternalEventSource::from_file_descriptor(tty_fd()?)
    }

    pub(crate) fn from_file_descriptor(input_fd: FileDesc<'static>) -> io::Result<Self> {
        let poll = Poll::new()?;
        let registry = poll.registry();

        let tty_raw_fd = input_fd.raw_fd();
        let mut tty_ev = SourceFd(&tty_raw_fd);
        registry.register(&mut tty_ev, TTY_TOKEN, Interest::READABLE)?;

        let mut signals = Signals::new([signal_hook::consts::SIGWINCH])?;
        registry.register(&mut signals, SIGNAL_TOKEN, Interest::READABLE)?;

        #[cfg(feature = "event-stream")]
        let waker = Waker::new(registry, WAKE_TOKEN)?;

        Ok(UnixInternalEventSource {
            poll,
            events: Events::with_capacity(3),
            parser: Parser::default(),
            tty_buffer: [0u8; TTY_BUFFER_SIZE],
            tty_fd: input_fd,
            signals,
            #[cfg(feature = "event-stream")]
            waker,
        })
    }
}

impl EventSource for UnixInternalEventSource {
    fn try_read(&mut self, timeout: Option<Duration>) -> io::Result<Option<InternalEvent>> {
        if let Some(event) = self.parser.next() {
            return Ok(Some(event));
        }

        let timeout = PollTimeout::new(timeout);

        loop {
            // cellix-crossterm: no longer than an Esc is held.
            let wait = self.parser.wait(timeout.leftover());
            if let Err(e) = self.poll.poll(&mut self.events, wait) {
                // Mio will throw an interrupted error in case of cursor position retrieval. We need to retry until it succeeds.
                // Previous versions of Mio (< 0.7) would automatically retry the poll call if it was interrupted (if EINTR was returned).
                // https://docs.rs/mio/0.7.0/mio/struct.Poll.html#notes
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                } else {
                    return Err(e);
                }
            };

            if self.events.is_empty() {
                // cellix-crossterm: an Esc's time is up, or only part of the timeout is.
                let held = self.parser.lone_esc().is_some();
                if let Some(event) = self.parser.release_esc() {
                    return Ok(Some(event));
                }
                if held && !timeout.elapsed() {
                    continue;
                }
                // No readiness events = timeout
                return Ok(None);
            }

            // cellix-crossterm: every token of the batch is taken before an event is returned.
            // mio's readiness is edge-triggered (kqueue's EV_CLEAR on macOS): a token left in
            // the batch isn't reported again until more comes. A SIGWINCH and the keys typed
            // just after it came in one batch, the Resize was returned, and the keys waited for
            // the next key typed. So the Resize is queued with the keys, in the order they came,
            // and the tty read as upstream reads it.
            for token in self.events.iter().map(|x| x.token()) {
                match token {
                    TTY_TOKEN => {
                        loop {
                            match self.tty_fd.read(&mut self.tty_buffer) {
                                // cellix-crossterm: closed, it reads as empty for ever, at once.
                                Ok(0) => break,
                                Ok(read_count) => {
                                    if read_count > 0 {
                                        self.parser.advance(
                                            &self.tty_buffer[..read_count],
                                            read_count == TTY_BUFFER_SIZE,
                                        );
                                    }
                                    // cellix-crossterm: not read again after one dropped, which
                                    // gives no event: a terminal that blocks would hold the
                                    // program in that read. More to come is a new edge.
                                    if self.parser.dropped && read_count < TTY_BUFFER_SIZE {
                                        break;
                                    }
                                }
                                Err(e) => {
                                    // No more data to read at the moment. We will receive another event
                                    if e.kind() == io::ErrorKind::WouldBlock {
                                        break;
                                    }
                                    // once more data is available to read.
                                    else if e.kind() == io::ErrorKind::Interrupted {
                                        continue;
                                    }
                                    // cellix-crossterm: nor does another error pass by reading
                                    // again. If it does pass, more to come is a new edge.
                                    break;
                                }
                            };

                            // cellix-crossterm: returned after the batch, where it was here.
                            if !self.parser.internal_events.is_empty() {
                                break;
                            }
                            // cellix-crossterm: nor is it read again with nothing there. Part of
                            // a sequence held the program in that read until the rest came.
                            if !self.tty_fd.has_more() {
                                break;
                            }
                        }
                    }
                    SIGNAL_TOKEN => {
                        if self.signals.pending().next() == Some(signal_hook::consts::SIGWINCH) {
                            // TODO Should we remove tput?
                            //
                            // This can take a really long time, because terminal::size can
                            // launch new process (tput) and then it parses its output. It's
                            // not a really long time from the absolute time point of view, but
                            // it's a really long time from the mio, async-std/tokio executor, ...
                            // point of view.
                            let new_size = crate::terminal::size()?;
                            // cellix-crossterm: queued, not returned, so the batch's tty token
                            // is still read.
                            self.parser.internal_events.push_back(InternalEvent::Event(
                                Event::Resize(new_size.0, new_size.1),
                            ));
                        }
                    }
                    #[cfg(feature = "event-stream")]
                    WAKE_TOKEN => {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Interrupted,
                            "Poll operation was woken up by `Waker::wake`",
                        ));
                    }
                    _ => unreachable!("Synchronize Evented handle registration & token handling"),
                }
            }

            // cellix-crossterm: the batch's first event, once all of it is taken.
            if let Some(event) = self.parser.next() {
                return Ok(Some(event));
            }

            // Processing above can take some time, check if timeout expired
            if timeout.elapsed() {
                return Ok(None);
            }
        }
    }

    // cellix-crossterm
    fn partial(&self) -> Option<std::time::Instant> {
        self.parser.partial()
    }

    // cellix-crossterm
    fn expire_partial(&mut self) {
        self.parser.expire_partial();
    }

    // cellix-crossterm
    fn lone_esc(&self) -> Option<std::time::Instant> {
        self.parser.lone_esc()
    }

    // cellix-crossterm
    fn begun(&self) -> usize {
        self.parser.buffer.len()
    }

    // cellix-crossterm
    #[cfg(test)]
    fn end_hold(&mut self) {
        let now = std::time::Instant::now();
        self.parser.held = self.parser.held.map(|_| now);
        self.parser.opening = self.parser.opening.map(|_| now);
        self.parser.report = self.parser.report.map(|_| now);
    }

    #[cfg(feature = "event-stream")]
    fn waker(&self) -> Waker {
        self.waker.clone()
    }
}

//
// Following `Parser` structure exists for two reasons:
//
//  * mimic anes Parser interface
//  * move the advancing, parsing, ... stuff out of the `try_read` method
//
#[derive(Debug)]
struct Parser {
    buffer: Vec<u8>,
    internal_events: VecDeque<InternalEvent>,
    // cellix-crossterm: when the sequence in `buffer` began, and whether it's to be dropped.
    began: Option<std::time::Instant>,
    expired: bool,
    // cellix-crossterm: whether the last bytes taken ended one that was dropped.
    dropped: bool,
    // cellix-crossterm: until when an Esc that ended a read may be a sequence's start, and whether
    // a `[` read later has joined it.
    held: Option<std::time::Instant>,
    joined: bool,
    // cellix-crossterm: whether that Esc is the second of ESC ESC, whose key has been given.
    second: bool,
    // cellix-crossterm: until when what may be a paste's opening, joined so, may be another
    // sequence's start as well.
    opening: Option<std::time::Instant>,
    // cellix-crossterm: until when what began `ESC [ ?` may be a report of the terminal's.
    report: Option<std::time::Instant>,
    // cellix-crossterm: whether the read that Esc ended was a full one, so what follows was most
    // likely sent with it.
    full: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Parser {
            // This buffer is used for -> 1 <- ANSI escape sequence. Are we
            // aware of any ANSI escape sequence that is bigger? Can we make
            // it smaller?
            //
            // Probably not worth spending more time on this as "there's a plan"
            // to use the anes crate parser.
            buffer: Vec::with_capacity(256),
            // TTY_BUFFER_SIZE is 1_024 bytes. How many ANSI escape sequences can
            // fit? What is an average sequence length? Let's guess here
            // and say that the average ANSI escape sequence length is 8 bytes. Thus
            // the buffer size should be 1024/8=128 to avoid additional allocations
            // when processing large amounts of data.
            //
            // There's no need to make it bigger, because when you look at the `try_read`
            // method implementation, all events are consumed before the next TTY_BUFFER
            // is processed -> events pushed.
            internal_events: VecDeque::with_capacity(128),
            began: None,
            expired: false,
            dropped: false,
            held: None,
            joined: false,
            second: false,
            opening: None,
            report: None,
            full: false,
        }
    }
}

#[cfg(test)]
impl UnixInternalEventSource {
    // cellix-crossterm: what the parser makes of one read, a full one or not.
    pub(super) fn slice(&mut self, read: &[u8], full: bool) -> Vec<InternalEvent> {
        self.parser.advance(read, full);
        self.parser.internal_events.drain(..).collect()
    }
}

impl Parser {
    // cellix-crossterm: since when a sequence is unfinished. Not a letter's own bytes, which are
    // typed text, nor a paste, which may take long, nor one that's to be dropped.
    fn partial(&self) -> Option<std::time::Instant> {
        let sequence = self.buffer.starts_with(b"\x1B") && !self.buffer.starts_with(b"\x1B[200~");
        self.began.filter(|_| sequence && !self.expired)
    }

    // cellix-crossterm: the unfinished sequence, and no other, gives no press as it ends.
    fn expire_partial(&mut self) {
        self.expired = self.partial().is_some();
    }

    // cellix-crossterm: until when an Esc that ended a read is held, with what has joined it.
    fn lone_esc(&self) -> Option<std::time::Instant> {
        self.held
    }

    // cellix-crossterm: how long to wait for input, for what's held to be given in time.
    fn wait(&self, left: Option<std::time::Duration>) -> Option<std::time::Duration> {
        let held = self
            .held
            .map(|until| until.saturating_duration_since(std::time::Instant::now()));
        match (held, left) {
            (Some(held), Some(left)) => Some(held.min(left)),
            (held, left) => held.or(left),
        }
    }

    // cellix-crossterm: nothing was there to read. What was held for its time was keys.
    fn release_esc(&mut self) -> Option<InternalEvent> {
        self.held
            .filter(|until| *until <= std::time::Instant::now())?;
        self.give_back();
        self.next()
    }

    // cellix-crossterm: what began with an Esc of its own read is no sequence: it's the key Esc,
    // and each byte after it what it is by itself, as if none had been held.
    fn give_back(&mut self) {
        let rest = self.buffer.split_off(1);
        let report = rest.starts_with(b"[?");
        self.buffer.clear();
        let mut esc = super::esc();
        if std::mem::take(&mut self.second) {
            super::mark(&mut esc, KeyEventState::SECOND);
        }
        if report {
            super::mark(&mut esc, KeyEventState::NO_REPORT);
        }
        self.internal_events.push_back(esc);
        self.held = None;
        self.opening = None;
        self.report = None;
        self.joined = false;
        self.expired = false;
        for byte in rest {
            self.buffer.push(byte);
            match parse_event(&self.buffer, true) {
                Ok(None) => {}
                Ok(Some(mut event)) => {
                    if report {
                        super::mark(&mut event, KeyEventState::NO_REPORT);
                    }
                    self.internal_events.push_back(event);
                    self.buffer.clear();
                }
                Err(_) => self.buffer.clear(),
            }
        }
        self.began = (!self.buffer.is_empty()).then(std::time::Instant::now);
    }

    fn advance(&mut self, buffer: &[u8], more: bool) {
        // cellix-crossterm: only `[` goes on with an Esc read before. A letter typed right after
        // it is no Alt+letter, and another sequence, as of a mouse that moved, is its own.
        // Where a full read ended there, a reply that follows was most likely sent with it.
        let full = std::mem::take(&mut self.full);
        if self.held.take().is_some() && self.buffer == b"\x1B" {
            match buffer.first() {
                Some(b'[') => self.joined = true,
                Some(b']' | b'_') if full => {}
                _ => self.give_back(),
            }
        }
        // cellix-crossterm: a paste's opening cut for longer than an Esc is held goes on only as
        // that. Anything else is no part of it: what there was were keys, and this is its own.
        let late = self
            .opening
            .take()
            .map_or(false, |until| until <= std::time::Instant::now());
        if late {
            let missing = &b"\x1B[200~"[self.buffer.len()..];
            let both = missing.len().min(buffer.len());
            if missing[..both] != buffer[..both] {
                self.give_back();
            }
        }
        // cellix-crossterm: nor does a report of the terminal's go on once its time is up. Where
        // the program was busy then and the rest is here, all of it, it isn't typed, but it's
        // no answer either.
        let mut buffer = buffer;
        if self
            .report
            .map_or(false, |until| until <= std::time::Instant::now())
        {
            match super::report_ends(&self.buffer, buffer) {
                Some(rest) => {
                    buffer = &buffer[rest..];
                    self.buffer.clear();
                    self.report = None;
                    self.joined = false;
                    self.second = false;
                    self.expired = false;
                }
                None => self.give_back(),
            }
        }
        // cellix-crossterm: whether what's unfinished after this began in it.
        let mut fresh = self.buffer.is_empty();
        self.dropped = false;
        for (idx, byte) in buffer.iter().enumerate() {
            let next = idx + 1 < buffer.len();
            let more = next || more;

            // cellix-crossterm: nor does an Esc go on with it, however soon.
            if self.joined && *byte == b'\x1B' {
                self.give_back();
                fresh = true;
            }
            // cellix-crossterm: nor does what's no part of a report go on with one's start. A
            // character that says so was typed with it.
            let mut refused = false;
            if self.buffer.starts_with(b"\x1B[?") && !report_goes_on(&self.buffer, *byte) {
                self.give_back();
                fresh = true;
                refused = matches!(*byte, b' '..=b'~');
            }
            self.buffer.push(*byte);
            // cellix-crossterm
            if self.buffer == b"\x1B\x1B" && next {
                continue;
            }
            let pair = self.buffer.len() == 2;
            if super::second_esc(&mut self.buffer) {
                if !self.expired {
                    self.internal_events.push_back(super::esc());
                    // Neither begins what came behind them.
                    if !pair && self.buffer.len() == 1 {
                        let mut second = super::esc();
                        super::mark(&mut second, KeyEventState::SECOND);
                        self.internal_events.push_back(second);
                    }
                } else {
                    self.dropped = true;
                }
                self.expired = false;
                fresh = true;
                // With a third right behind it, that one is a key of its own.
                // What it begins with a `[` isn't, if that's keys after all.
                self.second = pair || self.buffer.len() == 2;
            }
            // cellix-crossterm: an Esc that ends the read is held (`lone_esc`).
            let more = more || self.buffer == b"\x1B";

            match parse_event(&self.buffer, more) {
                Ok(Some(mut ie)) => {
                    if refused {
                        super::mark(&mut ie, KeyEventState::NO_REPORT);
                    }
                    // cellix-crossterm: by what it turned out to be.
                    if ie == InternalEvent::Report {
                        self.dropped = true;
                    } else if !self.expired || !super::presses(&ie) {
                        self.internal_events.push_back(ie);
                    } else {
                        self.dropped = true;
                    }
                    self.expired = false;
                    self.joined = false;
                    self.second = false;
                    fresh = true;
                    self.buffer.clear();
                }
                Ok(None) => {
                    // Event can't be parsed, because we don't have enough bytes for
                    // the current sequence. Keep the buffer and process next bytes.
                }
                Err(_) => {
                    // Event can't be parsed (not enough parameters, parameter is not a number, ...).
                    // Clear the buffer and continue with another sequence.
                    self.expired = false;
                    fresh = true;
                    // cellix-crossterm: Esc and `[` were typed, and then this.
                    if self.joined {
                        self.give_back();
                    } else {
                        self.second = false;
                        self.buffer.clear();
                    }
                }
            }
            // cellix-crossterm: a paste, or the mouse's, is nothing typed: it's as if it had come
            // with its Esc, however long the rest takes.
            self.joined &= !self.buffer.is_empty()
                && !self.buffer.starts_with(b"\x1B[200~")
                && !self.buffer.starts_with(b"\x1B[<");
        }
        // cellix-crossterm
        if self.buffer.is_empty() {
            self.began = None;
        } else if fresh {
            self.began = Some(std::time::Instant::now());
        }
        // cellix-crossterm: the start of a paste's opening waits for the rest of it as well, as its
        // text would be typed, with its Enters.
        let opening = self.buffer.len() > 2 && b"\x1B[200~".starts_with(&self.buffer);
        let until = std::time::Instant::now() + super::ESC_FOR;
        // cellix-crossterm: a report has its time from the `?`, however it's cut.
        if fresh {
            self.report = None;
        }
        if self.buffer.starts_with(b"\x1B[?") {
            let from = std::time::Instant::now();
            self.held = Some(*self.report.get_or_insert(from + super::REPORT_FOR));
        } else if self.joined && opening {
            let now = std::time::Instant::now();
            self.opening = Some(if late { now } else { until });
        } else if self.joined || self.buffer == b"\x1B" {
            self.held = Some(until);
            self.full = more && self.buffer == b"\x1B";
        }
    }
}

impl Iterator for Parser {
    type Item = InternalEvent;

    fn next(&mut self) -> Option<Self::Item> {
        self.internal_events.pop_front()
    }
}

// cellix-crossterm: what the parser makes of bytes in slices, with no terminal and no clock: for
// Cellix's tests of what it makes of the events in turn.
#[doc(hidden)]
#[derive(Default)]
pub struct Slices(Parser);

impl Slices {
    /// One read. However long the last one was ago, no time is up: `over` says so.
    pub fn read(&mut self, bytes: &[u8]) -> Vec<crate::event::Event> {
        let later = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        self.0.report = self.0.report.map(|_| later);
        self.0.opening = self.0.opening.map(|_| later);
        self.0.advance(bytes, false);
        self.events()
    }

    /// The time of what's held is up, with nothing there to read.
    pub fn over(&mut self) -> Vec<crate::event::Event> {
        if self.0.held.is_some() {
            self.0.give_back();
        }
        self.events()
    }

    /// For how long what's held of the last read may go on, if anything is: a report from its `?`.
    pub fn held(&self) -> Option<std::time::Duration> {
        let report = self.0.buffer.starts_with(b"\x1B[?");
        self.0.held.map(|_| {
            if report {
                super::REPORT_FOR
            } else {
                super::ESC_FOR
            }
        })
    }

    fn events(&mut self) -> Vec<crate::event::Event> {
        let events = self.0.internal_events.drain(..);
        events
            .filter_map(|event| match event {
                InternalEvent::Event(event) => Some(event),
                _ => None,
            })
            .collect()
    }
}
