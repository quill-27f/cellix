//! A client's own writer (#411), over real sockets: whoever sends never waits, what was owed is
//! still written, and no thread stays for a client that doesn't read.

#![cfg(unix)]

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use cellix_render::Pixels;
use cellix_wire::{
    BitmapHead, ClientMsg, Conn, Room, ServerMsg, Shut, Stream, StreamOptions, Went, Writers, grid,
    ledger,
};

/// How long something that must come is waited for: a loaded machine is slow.
const WAIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Gate {
    Shut,
    /// So many bytes more may go.
    Open(usize),
    Broken,
}

/// Holds a writer where the test wants it, as a full socket does, and in its flush if it says so.
#[derive(Clone)]
struct Held(Arc<(Mutex<Gate>, Condvar)>, Arc<AtomicBool>);

impl Held {
    fn set(&self, gate: Gate) {
        *self.0.0.lock().unwrap() = gate;
        self.0.1.notify_all();
    }
}

struct Gated(Held, UnixStream);

impl Write for Gated {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut gate = self.0.0.0.lock().unwrap();
        loop {
            match *gate {
                Gate::Broken => return Err(io::ErrorKind::BrokenPipe.into()),
                Gate::Shut | Gate::Open(0) => gate = self.0.0.1.wait(gate).unwrap(),
                Gate::Open(left) => {
                    let n = self.1.write(&bytes[..bytes.len().min(left)])?;
                    if left != usize::MAX {
                        *gate = Gate::Open(left - n);
                    }
                    return Ok(n);
                }
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut gate = self.0.0.0.lock().unwrap();
        while self.0.1.load(Ordering::SeqCst) && *gate != Gate::Broken {
            gate = self.0.0.1.wait(gate).unwrap();
        }
        Ok(())
    }
}

impl Drop for Gated {
    fn drop(&mut self) {
        let _ = self.1.shutdown(std::net::Shutdown::Both);
    }
}

type Server = Stream<ServerMsg, ClientMsg>;

struct One {
    server: Server,
    end: UnixStream,
    gate: Held,
    writers: Writers,
    woken: Arc<AtomicUsize>,
}

fn room() -> Room {
    Room {
        behind: 1000,
        once: 10_000,
        drain: WAIT,
    }
}

/// A server's end with its writer held, and the client's socket.
fn one(room: Room) -> One {
    let (a, end) = UnixStream::pair().unwrap();
    let gate = Held(
        Arc::new((Mutex::new(Gate::Shut), Condvar::new())),
        Arc::default(),
    );
    let (writers, woken) = (Writers::default(), Arc::new(AtomicUsize::new(0)));
    let shut: Shut = {
        let (gate, a) = (gate.clone(), a.try_clone().unwrap());
        Arc::new(move || {
            gate.set(Gate::Broken);
            let _ = a.shutdown(std::net::Shutdown::Both);
        })
    };
    let wakes = woken.clone();
    let server = Stream::queued(
        a.try_clone().unwrap(),
        Gated(gate.clone(), a),
        shut,
        room,
        &writers,
        move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        },
    )
    .unwrap();
    One {
        server,
        end,
        gate,
        writers,
        woken,
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < WAIT, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// All that comes till the connection ends, or till `count` have come.
fn read(end: &UnixStream, count: usize) -> Vec<ServerMsg> {
    let mut client = Stream::<ClientMsg, ServerMsg>::new(
        end.try_clone().unwrap(),
        end.try_clone().unwrap(),
        StreamOptions::default(),
    );
    let mut came = Vec::new();
    until("what was sent, or the end", || {
        came.extend(std::iter::from_fn(|| client.try_recv()));
        came.len() >= count || client.closed()
    });
    came
}

fn said(n: usize, length: usize) -> ServerMsg {
    ServerMsg::Said(format!("{n:03}{}", "x".repeat(length)))
}

fn picture(id: u64, length: usize) -> ServerMsg {
    ServerMsg::Bitmap(BitmapHead {
        id,
        width: 1,
        height: 1,
        kind: Pixels::Rgba,
        deflated: false,
        encoding: Default::default(),
        bytes: Arc::new((0..length).map(|n| (n / 7) as u8).collect()),
    })
}

/// Sending to a client that takes nothing returns at once. It's behind from the mark on, and
/// whoever sends is woken as it's under it again, and only then.
#[test]
fn sending_never_waits_and_the_mark_wakes() {
    let mut one = one(room());
    let began = Instant::now();
    one.server.send(&said(0, 500)).unwrap();
    assert!(!one.server.behind());
    one.server.send(&said(1, 600)).unwrap();
    assert!(one.server.behind(), "with what the writer has in hand");
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(one.server.receipt().went(), Went::Waiting);
    one.gate.set(Gate::Open(20));
    std::thread::sleep(Duration::from_millis(50));
    assert!(one.server.behind(), "still over it");
    assert_eq!(one.woken.load(Ordering::SeqCst), 0);
    one.gate.set(Gate::Open(usize::MAX));
    until("under the mark", || !one.server.behind());
    until("woken", || one.woken.load(Ordering::SeqCst) == 1);
    until("written", || one.server.receipt().went() == Went::Written);
    assert_eq!(read(&one.end, 2), [said(0, 500), said(1, 600)]);
    assert_eq!(one.woken.load(Ordering::SeqCst), 1, "nobody watched it");
}

/// Who watches a message is woken as it's settled, written or failed.
#[test]
fn a_watched_receipt_wakes_as_it_settles() {
    for (gate, went) in [
        (Gate::Open(usize::MAX), Went::Written),
        (Gate::Broken, Went::Failed),
    ] {
        let mut one = one(room());
        one.server.send(&said(0, 1)).unwrap();
        let receipt = one.server.receipt();
        receipt.watch();
        one.gate.set(gate);
        until("woken", || one.woken.load(Ordering::SeqCst) > 0);
        until("settled", || receipt.went() == went);
    }
}

/// A burst that's begun goes in whole, however large, and counts nothing towards what's kept of
/// what is said once: two pictures over that limit, and a screen's frame, all come and fit.
#[test]
fn large_pictures_end_no_client() {
    let mut one = one(room());
    let grid = cellix_render::Grid::new(40, 10, cellix_render::Style::default());
    let mut sent = ledger::Sent::with_budget(1 << 20);
    let (frame, _) = (grid::Sender::new().frame(&grid, None, &mut sent)).unwrap();
    let burst = [
        picture(1, 30_000),
        picture(2, 30_000),
        ServerMsg::Frame(frame),
    ];
    for msg in &burst {
        one.server.send(msg).unwrap();
    }
    assert!(one.server.behind());
    assert!(!one.server.gone(), "it stays");
    assert!(!one.server.over(9_000), "none of it is said once");
    one.gate.set(Gate::Open(usize::MAX));
    assert_eq!(read(&one.end, 3), burst);
}

/// What's said once has a limit, which ends a client that reads none of it: at once to whoever
/// asks, before the reader's end has seen anything, and all that waited is thrown away.
#[test]
fn too_much_said_once_ends_the_client() {
    let mut one = one(room());
    let mut receipts = Vec::new();
    for n in 0..3 {
        one.server.send(&said(n, 3000)).unwrap();
        receipts.push(one.server.receipt());
    }
    assert!(!one.server.over(900) && one.server.over(1000));
    assert!(!one.server.gone());
    assert!(one.server.send(&said(3, 3000)).is_err());
    assert!(one.server.gone(), "known at once");
    assert!(one.server.send(&said(4, 1)).is_err());
    assert_eq!(one.server.receipt().went(), Went::Failed);
    until("all told", || {
        receipts.iter().all(|r| r.went() == Went::Failed)
    });
    until("its thread is gone", || one.writers.count() == 0);
}

/// A picture waits as the one the workspace holds, not as a copy. Over a remote link the writer
/// deflates it, and its header says so.
#[test]
fn a_picture_waits_shared_and_is_deflated_as_it_is_written() {
    for remote in [false, true] {
        let mut one = one(room());
        one.server.set_deflate(remote);
        let ServerMsg::Bitmap(head) = picture(1, 50_000) else {
            unreachable!()
        };
        // One ahead of it that the writer has in hand.
        one.server.send(&said(0, 1)).unwrap();
        one.server.send(&ServerMsg::Bitmap(head.clone())).unwrap();
        assert_eq!(Arc::strong_count(&head.bytes), 2, "shared, not deflated");
        one.gate.set(Gate::Open(usize::MAX));
        let ServerMsg::Bitmap(came) = read(&one.end, 2).pop().unwrap() else {
            panic!("a picture")
        };
        assert_eq!(came.deflated, remote);
        assert_eq!(came.bytes.len() < head.bytes.len(), remote);
        let mut held = ledger::Held::new();
        held.take(came).unwrap();
        assert_eq!(held.get(1).unwrap().pixels, head.bytes);
        until("all of it counted off", || !one.server.behind());
        until("let go of", || Arc::strong_count(&head.bytes) == 1);
    }
}

/// Frames that continue one another's stream, with a file's bytes and a picture between them,
/// all read right at a client that takes a few bytes at a time.
#[test]
fn a_slow_reader_reads_all_of_it_in_order() {
    let mut one = one(Room {
        once: 1 << 20,
        ..room()
    });
    one.server.set_deflate(true);
    one.server.enable_grid_history();
    let mut sender = grid::Sender::new();
    let mut sent = ledger::Sent::with_budget(1 << 20);
    let (mut all, mut last) = (Vec::new(), None);
    for n in 0..30 {
        let style = cellix_render::Style::default();
        let mut grid = cellix_render::Grid::new(80, 24, style);
        for y in 0..24 {
            grid.put_str(0, y, &format!("line {} of turn {n}", y * n), style, 80);
        }
        let (frame, _) = sender.frame(&grid, None, &mut sent).unwrap();
        all.push(ServerMsg::Frame(frame));
        all.push(ServerMsg::Files(cellix_wire::files::Reply::Data {
            id: 1,
            bytes: vec![n as u8; 3000],
        }));
        all.push(picture(u64::from(n), 2000));
        last = Some(grid);
    }
    for msg in &all {
        one.server.send(msg).unwrap();
    }
    let (gate, count) = (one.gate.clone(), all.len());
    let opener = std::thread::spawn(move || {
        for _ in 0..300 {
            gate.set(Gate::Open(97));
            std::thread::sleep(Duration::from_micros(200));
        }
        gate.set(Gate::Open(usize::MAX));
    });
    let came = read(&one.end, count);
    opener.join().unwrap();
    assert_eq!(came.len(), count);
    let (mut mirror, mut held) = (grid::Mirror::new(), ledger::Held::new());
    for (came, sent) in came.into_iter().zip(&all) {
        match (came, sent) {
            (ServerMsg::Bitmap(head), ServerMsg::Bitmap(was)) => {
                let id = head.id;
                held.take(head).unwrap();
                assert_eq!(held.get(id).unwrap().pixels, was.bytes);
            }
            (came, sent) => {
                assert_eq!(&came, sent);
                if let ServerMsg::Frame(frame) = came {
                    mirror.apply(frame, &held).unwrap();
                }
            }
        }
    }
    assert_eq!(Some(mirror.grid()), last.as_ref());
}

/// One that shuts its writing half, as the stdio bridge does, reads all it was owed after it was
/// let go of, and then the end.
#[test]
fn what_was_owed_is_read_after_the_letting_go() {
    let mut one = one(room());
    let all: Vec<_> = (0..5).map(|n| said(n, 1000)).collect();
    for msg in &all {
        one.server.send(msg).unwrap();
    }
    one.end.shutdown(std::net::Shutdown::Write).unwrap();
    until("its going is seen", || one.server.gone());
    drop(one.server);
    assert_eq!(one.writers.count(), 1, "it still writes");
    one.gate.set(Gate::Open(usize::MAX));
    assert_eq!(read(&one.end, usize::MAX), all);
    until("its thread is gone", || one.writers.count() == 0);
}

/// Let go of, one that trickles, or takes nothing of a write that stands, has till the end and no
/// longer: no thread stays. Attached, one that trickles is kept past it.
#[test]
fn one_let_go_of_has_an_end_however_it_gets_on() {
    let short = Room {
        drain: Duration::from_millis(300),
        ..room()
    };
    for trickles in [false, true] {
        let mut one = one(short);
        one.server.send(&said(0, 9000)).unwrap();
        let (gate, over) = (one.gate.clone(), Arc::new(AtomicUsize::new(0)));
        let its = over.clone();
        let drops = std::thread::spawn(move || {
            while trickles && its.load(Ordering::SeqCst) == 0 {
                if *gate.0.0.lock().unwrap() == Gate::Broken {
                    return;
                }
                gate.set(Gate::Open(1));
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        std::thread::sleep(short.drain * 2);
        assert!(!one.server.gone(), "kept while it's attached");
        assert_eq!(one.writers.count(), 1);
        let receipt = one.server.receipt();
        let began = Instant::now();
        drop(one.server);
        assert!(began.elapsed() < short.drain, "letting go doesn't wait");
        until("its thread is gone", || one.writers.count() == 0);
        assert!(began.elapsed() >= short.drain, "it had its time");
        assert_eq!(receipt.went(), Went::Failed);
        over.store(1, Ordering::SeqCst);
        drops.join().unwrap();
    }
}

/// The end is kept too where nothing is left to count: with a small picture's header written and
/// its bytes standing, and with every byte written and the flush standing.
#[test]
fn a_standing_write_with_nothing_left_to_count_has_an_end() {
    let short = Room {
        drain: Duration::from_millis(300),
        ..room()
    };
    let small = picture(1, 4);
    let ServerMsg::Bitmap(head) = &small else {
        unreachable!()
    };
    let mut header = Vec::new();
    cellix_wire::write(&mut header, &small, false).unwrap();
    // The bytes' own frame begins with its kind and length.
    let header = header.len() + 5;
    for (case, open) in [("the header", header), ("all but the flush", usize::MAX)] {
        let mut one = one(short);
        if open == usize::MAX {
            one.gate.1.store(true, Ordering::SeqCst);
        }
        one.server.send(&small).unwrap();
        one.gate.set(Gate::Open(open));
        let mut came = vec![0; header];
        one.end.read_exact(&mut came).unwrap();
        if open == usize::MAX {
            let mut bytes = [0; 4];
            one.end.read_exact(&mut bytes).unwrap();
            assert_eq!(bytes[..], head.bytes[..]);
            until("all counted", || {
                one.server.receipt().went() == Went::Written
            });
        } else {
            assert_eq!(one.server.receipt().went(), Went::Waiting);
        }
        assert_eq!(one.writers.count(), 1, "{case}: it stands");
        drop(one.server);
        until("its thread is gone", || one.writers.count() == 0);
    }
}

/// The same with the system's own socket: a write that stands in a full one, begun before the
/// letting go, is broken off from outside.
#[test]
fn a_write_that_stands_in_a_full_socket_is_broken_off() {
    let (a, mut end) = UnixStream::pair().unwrap();
    let writers = Writers::default();
    let other = a.try_clone().unwrap();
    let shut: Shut = Arc::new(move || {
        let _ = other.shutdown(std::net::Shutdown::Both);
    });
    let room = Room {
        drain: Duration::from_millis(300),
        ..Room::default()
    };
    let reader = a.try_clone().unwrap();
    let mut server: Server = Stream::queued(reader, a, shut, room, &writers, || {}).unwrap();
    server.send(&said(0, 8 << 20)).unwrap();
    // It has begun: its first bytes are here.
    end.read_exact(&mut [0; 5]).unwrap();
    let receipt = server.receipt();
    drop(server);
    until("its thread is gone", || writers.count() == 0);
    assert_eq!(receipt.went(), Went::Failed);
}

/// The end of the process waits for all writers together, no longer than it says, and breaks off
/// what stands. After that count none begins, and the connection is closed.
#[test]
fn the_end_waits_for_all_writers_once() {
    let writers = Writers::default();
    let begin = || {
        let (a, end) = UnixStream::pair().unwrap();
        let other = a.try_clone().unwrap();
        let shut: Shut = Arc::new(move || {
            let _ = other.shutdown(std::net::Shutdown::Both);
        });
        let reader = a.try_clone().unwrap();
        let server: Option<Server> =
            Stream::queued(reader, a, shut, Room::default(), &writers, || {});
        (server, end)
    };
    let (reads, end) = begin();
    let mut reads = reads.unwrap();
    reads.send(&said(0, 10)).unwrap();
    let mut stalled = Vec::new();
    for _ in 0..3 {
        let (server, end) = begin();
        let mut server = server.unwrap();
        server.send(&said(1, 8 << 20)).unwrap();
        drop(server);
        stalled.push(end);
    }
    drop(reads);
    let (began, within) = (Instant::now(), Duration::from_millis(500));
    assert!(!writers.finish(within), "three stand");
    assert!(began.elapsed() >= within);
    assert!(began.elapsed() < within * 3, "together, not in turn");
    assert_eq!(read(&end, usize::MAX), [said(0, 10)]);
    until("no thread stays", || writers.count() == 0);
    let (late, mut end) = begin();
    assert!(late.is_none(), "none begins after the count");
    assert_eq!(end.read(&mut [0; 1]).unwrap(), 0, "it's closed");
    assert!(writers.finish(WAIT), "nothing to wait for");
}

#[path = "../../test_env.rs"]
mod test_env;
