// Only the native browser (macOS) opens a door; the console's own side of it is built everywhere.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

//! A door from the browser's loopback listeners to the guest's own loopback, over a Vitrine
//! console (#179). The console and its channels live on the window's thread; a listener's
//! threads do not. A thread asks at the `Door` for a connection to a guest port and gets a
//! `Line`: bytes up to the guest and what comes back, with the credit that keeps one page's
//! download from filling the shared line. The window's pump (`Server::pump`) opens each
//! connection on the console and moves bytes between it and its `Line`.
//!
//! Nothing here decides which ports may be asked for: the browser's forward rules (only
//! loopback, only what a page or the person asked for) run before a thread calls `dial`, and
//! the guest's helper connects to its own 127.0.0.1 and ::1 and nothing else. The helper can't
//! check that approval, so Desktop is the one that holds to it.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How a connection ended, as the guest's helper says it. Only `Closed` is a whole transfer:
/// the others are a cut-off one, and reach the page as a reset, never as a clean end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Closed,
    Lost,
    Refused,
    Bad,
}

impl End {
    pub fn word(word: &str) -> Option<Self> {
        Some(match word {
            "closed" => Self::Closed,
            "lost" => Self::Lost,
            "refused" => Self::Refused,
            "bad" => Self::Bad,
            _ => return None,
        })
    }
}

/// What the guest sends on a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Data(Vec<u8>),
    /// The guest's side has nothing more to send (the helper's `.`): a half-close.
    Finished,
    End(End),
}

/// What a connection's thread sends to the guest.
#[derive(Debug, PartialEq, Eq)]
pub enum Up {
    Data(Vec<u8>),
    /// This side has nothing more to send: the guest's socket is shut for writing.
    Finished,
    /// `n` bytes of the guest's output were written to the page: the guest may send `n` more.
    Credit(u32),
    /// The page's side is gone: end the connection.
    Drop,
}

/// One connection, for the threads that serve a page's socket.
pub struct Line {
    pub events: Receiver<Event>,
    pub up: Upstream,
}

/// The way up, which wakes the window's pump after each send.
#[derive(Clone)]
pub struct Upstream {
    to: SyncSender<Up>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Upstream {
    /// Waits while the way up is full: the page's socket is read no faster than the console
    /// carries it. `Err` once the connection is gone.
    pub fn send(&self, up: Up) -> Result<(), ()> {
        self.to.send(up).map_err(|_| ())?;
        (self.wake)();
        Ok(())
    }
}

struct Ask {
    port: u16,
    reply: Sender<Result<Line, String>>,
}

/// The listener threads' handle. Cheap to clone.
#[derive(Clone)]
pub struct Door {
    asks: Sender<Ask>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Lives as long as the window's `Server`: a listener that sees it gone ends.
    alive: Weak<()>,
    /// Page connections live now, over all of this console's forwards.
    slots: Arc<std::sync::atomic::AtomicUsize>,
}

/// The most page connections one console carries at once; the ones past it are reset.
pub const MAX_CONNECTIONS: usize = 64;

/// One of a console's page-connection slots, given back when dropped.
pub struct Slot(Arc<std::sync::atomic::AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// How long a thread waits for the window to open its connection on the console.
const DIAL_WAIT: Duration = Duration::from_secs(8);
/// Chunks waiting to go up on one connection before its socket's reader waits.
const UP_QUEUE: usize = 32;

impl Door {
    /// A slot for one more page connection, or none when the console already carries the most.
    pub fn admit(&self) -> Option<Slot> {
        use std::sync::atomic::Ordering::SeqCst;
        if self.slots.fetch_add(1, SeqCst) >= MAX_CONNECTIONS {
            self.slots.fetch_sub(1, SeqCst);
            return None;
        }
        Some(Slot(self.slots.clone()))
    }

    /// A connection to `port` on the guest's loopback. It returns once the window has put the
    /// request on the console; a port nothing listens on is told afterwards, as `End::Refused`.
    pub fn dial(&self, port: u16) -> Result<Line, String> {
        let (reply, answer) = mpsc::channel();
        self.asks
            .send(Ask { port, reply })
            .map_err(|_| "The console is gone.".to_string())?;
        (self.wake)();
        match answer.recv_timeout(DIAL_WAIT) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => Err("The console did not answer.".into()),
            Err(RecvTimeoutError::Disconnected) => Err("The console is gone.".into()),
        }
    }

    /// Whether the window that serves this door is still there.
    pub fn open(&self) -> bool {
        self.alive.strong_count() > 0
    }
}

/// A connection as the console shows it to the pump.
pub trait Wire {
    /// `op` is the helper's: 'i' bytes up, 'e' half-close, 'x' end, 'a' credit (`data` is the
    /// number in decimal).
    fn send(&self, op: char, data: &[u8]) -> Result<(), String>;
    fn read(&self) -> Option<Event>;
}

struct Live {
    wire: Box<dyn Wire>,
    up: Receiver<Up>,
    events: Sender<Event>,
    ended: bool,
    /// What the page sent that the console had no room for yet: sent first, next turn.
    held: Option<Vec<u8>>,
}

/// The window's end: opens connections on the console and moves their bytes.
pub struct Server {
    asks: Receiver<Ask>,
    live: HashMap<u64, Live>,
    next: u64,
    wake: Arc<dyn Fn() + Send + Sync>,
    _alive: Arc<()>,
}

pub fn pair(wake: impl Fn() + Send + Sync + 'static) -> (Door, Server) {
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
    let (asks, requests) = mpsc::channel();
    let alive = Arc::new(());
    (
        Door {
            asks,
            wake: wake.clone(),
            alive: Arc::downgrade(&alive),
            slots: Arc::default(),
        },
        Server {
            asks: requests,
            live: HashMap::new(),
            next: 1,
            wake,
            _alive: alive,
        },
    )
}

impl Server {
    /// Takes the requests that came in, moves what each connection has to say in each direction
    /// and lets go of the ones that ended. `open` puts a connection on the console. Returns
    /// whether anything is still live, so the caller keeps calling while it is.
    pub fn pump(&mut self, mut open: impl FnMut(u16) -> Result<Box<dyn Wire>, String>) -> bool {
        while let Ok(ask) = self.asks.try_recv() {
            match open(ask.port) {
                Ok(wire) => {
                    let (to, up) = mpsc::sync_channel(UP_QUEUE);
                    let (events, line_events) = mpsc::channel();
                    let line = Line {
                        events: line_events,
                        up: Upstream {
                            to,
                            wake: self.wake.clone(),
                        },
                    };
                    if ask.reply.send(Ok(line)).is_ok() {
                        self.live.insert(
                            self.next,
                            Live {
                                wire,
                                up,
                                events,
                                ended: false,
                                held: None,
                            },
                        );
                        self.next += 1;
                    } else {
                        let _ = wire.send('x', &[]);
                    }
                }
                Err(why) => {
                    let _ = ask.reply.send(Err(why));
                }
            }
        }
        self.live.retain(|_, c| !c.ended);
        for c in self.live.values_mut() {
            // Terminals' bytes are not here, so a busy page never holds the pump: a bounded
            // number of chunks each way per turn.
            // A chunk the console had no room for goes first. A console that is gone says so
            // from `read` below, so a refusal here never ends the connection by itself.
            if let Some(bytes) = c.held.take()
                && c.wire.send('i', &bytes).is_err()
            {
                c.held = Some(bytes);
            }
            for _ in 0..UP_QUEUE {
                if c.held.is_some() {
                    break;
                }
                match c.up.try_recv() {
                    Ok(Up::Data(bytes)) => {
                        if c.wire.send('i', &bytes).is_err() {
                            c.held = Some(bytes);
                        }
                    }
                    Ok(Up::Finished) => {
                        let _ = c.wire.send('e', &[]);
                    }
                    Ok(Up::Credit(n)) => {
                        let _ = c.wire.send('a', n.to_string().as_bytes());
                    }
                    Ok(Up::Drop) | Err(TryRecvError::Disconnected) => {
                        let _ = c.wire.send('x', &[]);
                        c.ended = true;
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                }
            }
            while !c.ended {
                match c.wire.read() {
                    Some(event) => {
                        let end = matches!(event, Event::End(_));
                        if c.events.send(event).is_err() {
                            let _ = c.wire.send('x', &[]);
                            c.ended = true;
                        }
                        c.ended |= end;
                    }
                    None => break,
                }
            }
        }
        self.live.retain(|_, c| !c.ended);
        !self.live.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    type Said = Arc<Mutex<Vec<(char, Vec<u8>)>>>;

    /// A connection the test drives from the guest's side.
    #[derive(Clone, Default)]
    struct Fake {
        said: Said,
        coming: Arc<Mutex<std::collections::VecDeque<Event>>>,
        /// How many page chunks the console refuses before it takes one.
        busy: Arc<Mutex<usize>>,
    }

    impl Wire for Fake {
        fn send(&self, op: char, data: &[u8]) -> Result<(), String> {
            if op == 'i' {
                let mut busy = self.busy.lock().unwrap();
                if *busy > 0 {
                    *busy -= 1;
                    return Err("Console busy".into());
                }
            }
            self.said.lock().unwrap().push((op, data.to_vec()));
            Ok(())
        }
        fn read(&self) -> Option<Event> {
            self.coming.lock().unwrap().pop_front()
        }
    }

    fn served() -> (Door, Server) {
        pair(|| {})
    }

    #[test]
    fn a_thread_asks_the_door_and_the_pump_opens_it_on_the_console() {
        let (door, mut server) = served();
        let fake = Fake::default();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let handle = std::thread::spawn(move || door.dial(5173).map(|line| line.up));
        // The pump runs on the window's thread; the dial waits for it.
        let mut up = None;
        for _ in 0..200 {
            server.pump(|port| {
                asked.lock().unwrap().push(port);
                Ok(Box::new(fake.clone()))
            });
            if asked.lock().unwrap().len() == 1 {
                up = Some(handle);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let up = up.expect("asked").join().unwrap().expect("a line");
        assert_eq!(*asked.lock().unwrap(), [5173]);
        up.send(Up::Data(b"GET /".to_vec())).unwrap();
        up.send(Up::Finished).unwrap();
        up.send(Up::Credit(4096)).unwrap();
        server.pump(|_| unreachable!());
        let said = fake.said.lock().unwrap().clone();
        assert_eq!(
            said,
            [
                ('i', b"GET /".to_vec()),
                ('e', Vec::new()),
                ('a', b"4096".to_vec())
            ]
        );
    }

    #[test]
    fn the_sixty_fifth_page_connection_is_refused_and_a_closed_one_lets_the_next_in() {
        let (door, _server) = served();
        let mut held: Vec<Slot> = (0..MAX_CONNECTIONS)
            .map(|_| door.admit().expect("room"))
            .collect();
        assert!(door.admit().is_none(), "the 65th");
        held.pop();
        let next = door.admit();
        assert!(next.is_some(), "a slot given back");
        assert!(door.admit().is_none());
    }

    #[test]
    fn a_page_chunk_the_console_had_no_room_for_waits_and_goes_first_without_ending_the_connection()
    {
        let (door, mut server) = served();
        let fake = Fake::default();
        *fake.busy.lock().unwrap() = 2;
        let line = line_for(&mut server, &door, &fake);
        line.up.send(Up::Data(b"one".to_vec())).unwrap();
        line.up.send(Up::Data(b"two".to_vec())).unwrap();
        line.up.send(Up::Finished).unwrap();
        for _ in 0..4 {
            server.pump(|_| unreachable!());
        }
        let said = fake.said.lock().unwrap().clone();
        assert_eq!(
            said,
            [
                ('i', b"one".to_vec()),
                ('i', b"two".to_vec()),
                ('e', Vec::new())
            ],
            "in order, nothing lost, and the half-close behind the bytes"
        );
        assert!(line.events.try_recv().is_err(), "no end was told");
    }

    fn line_for(server: &mut Server, door: &Door, fake: &Fake) -> Line {
        let (door, fake) = (door.clone(), fake.clone());
        let handle = std::thread::spawn(move || door.dial(80));
        for _ in 0..200 {
            server.pump(|_| Ok(Box::new(fake.clone())));
            if handle.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        handle.join().unwrap().expect("a line")
    }

    #[test]
    fn what_the_guest_sends_reaches_the_line_and_an_end_lets_the_connection_go() {
        let (door, mut server) = served();
        let fake = Fake::default();
        let line = line_for(&mut server, &door, &fake);
        {
            let mut coming = fake.coming.lock().unwrap();
            coming.push_back(Event::Data(b"hello".to_vec()));
            coming.push_back(Event::Finished);
            coming.push_back(Event::End(End::Closed));
        }
        assert!(
            !server.pump(|_| unreachable!()),
            "an ended connection is let go"
        );
        assert_eq!(
            line.events.try_recv().unwrap(),
            Event::Data(b"hello".to_vec())
        );
        assert_eq!(line.events.try_recv().unwrap(), Event::Finished);
        assert_eq!(line.events.try_recv().unwrap(), Event::End(End::Closed));
    }

    #[test]
    fn a_cut_off_connection_reaches_the_line_as_lost_not_as_closed() {
        let (door, mut server) = served();
        let fake = Fake::default();
        let line = line_for(&mut server, &door, &fake);
        fake.coming.lock().unwrap().push_back(Event::End(End::Lost));
        server.pump(|_| unreachable!());
        assert_eq!(line.events.try_recv().unwrap(), Event::End(End::Lost));
        assert_eq!(End::word("lost"), Some(End::Lost));
        assert_ne!(End::word("lost"), End::word("closed"));
    }

    #[test]
    fn a_page_that_goes_ends_the_guests_connection_once() {
        let (door, mut server) = served();
        let fake = Fake::default();
        let line = line_for(&mut server, &door, &fake);
        line.up.send(Up::Drop).unwrap();
        assert!(!server.pump(|_| unreachable!()));
        server.pump(|_| unreachable!());
        let said = fake.said.lock().unwrap().clone();
        assert_eq!(said, [('x', Vec::new())]);
    }

    #[test]
    fn a_line_dropped_without_a_word_still_ends_the_connection() {
        let (door, mut server) = served();
        let fake = Fake::default();
        let line = line_for(&mut server, &door, &fake);
        drop(line);
        assert!(!server.pump(|_| unreachable!()));
        assert_eq!(fake.said.lock().unwrap().clone(), [('x', Vec::new())]);
    }

    #[test]
    fn a_console_that_cannot_open_the_connection_says_so_to_the_thread() {
        let (door, mut server) = served();
        let handle = std::thread::spawn(move || door.dial(80).map(|_| ()));
        for _ in 0..200 {
            server.pump(|_| Err("Console busy".into()));
            if handle.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(handle.join().unwrap(), Err("Console busy".to_string()));
    }

    #[test]
    fn a_door_whose_window_is_gone_says_so_at_once() {
        let (door, server) = served();
        drop(server);
        assert!(!door.open());
        assert_eq!(door.dial(80).err().as_deref(), Some("The console is gone."));
    }
}
