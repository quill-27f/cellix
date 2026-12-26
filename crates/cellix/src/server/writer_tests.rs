//! Windows that read late or never, over real sockets with a writer each (#411), as
//! `serve::run_after` gives them. A gate stands for the full socket, so no test hangs on how
//! much a system's own holds.

use super::super::state_harness::StateClient;
use super::*;
use cellix_wire::{Room, Shut, Stream, StreamOptions, Writers};
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Condvar, Mutex};

/// How long something that must come is waited for: a loaded machine is slow.
const WAIT: Duration = Duration::from_secs(20);

fn shuts(socket: &UnixStream) -> impl Fn() + Send + Sync + 'static {
    let socket = socket.try_clone().unwrap();
    move || {
        let _ = socket.shutdown(std::net::Shutdown::Both);
    }
}

/// A server's end of `socket` with a writer of its own.
pub(super) fn queued(
    socket: UnixStream,
    room: Room,
    writers: &Writers,
) -> Stream<ServerMsg, ClientMsg> {
    let shut: Shut = Arc::new(shuts(&socket));
    let reader = socket.try_clone().unwrap();
    Stream::queued(reader, socket, shut, room, writers, || {}).unwrap()
}

/// Whether bytes go out: not yet, freely, or never again.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Held,
    Open,
    Broken,
}

#[derive(Clone)]
struct Gate(Arc<(Mutex<Way>, Condvar)>);

impl Gate {
    fn set(&self, way: Way) {
        *self.0.0.lock().unwrap() = way;
        self.0.1.notify_all();
    }
}

struct Gated(Gate, UnixStream);

impl Write for Gated {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let held = self.0.0.0.lock().unwrap();
        let way = *(self.0.0.1.wait_while(held, |way| *way == Way::Held)).unwrap();
        if way == Way::Broken {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.1.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Gated {
    fn drop(&mut self) {
        let _ = self.1.shutdown(std::net::Shutdown::Both);
    }
}

/// A window over a socket whose writer the test holds.
struct Far {
    conn: ClientConn,
    held: Held,
    gate: Gate,
    writers: Writers,
    woken: Arc<AtomicUsize>,
}

/// Any byte unsent makes one behind.
fn narrow() -> Room {
    Room {
        behind: 1,
        ..Room::default()
    }
}

/// Connects one to `core` that has said `said`, its writer free.
fn far(core: &mut Core, said: Option<ClientMsg>, room: Room) -> Far {
    let (a, b) = UnixStream::pair().unwrap();
    let gate = Gate(Arc::new((Mutex::new(Way::Open), Condvar::new())));
    let (writers, woken) = (Writers::default(), Arc::new(AtomicUsize::new(0)));
    let (its, end) = (gate.clone(), shuts(&a));
    let shut: Shut = Arc::new(move || {
        its.set(Way::Broken);
        end();
    });
    let wakes = woken.clone();
    let reader = a.try_clone().unwrap();
    let writer = Gated(gate.clone(), a);
    let server = Stream::queued(reader, writer, shut, room, &writers, move || {
        wakes.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    core.connect(Box::new(server)).unwrap();
    let options = StreamOptions::default();
    let client = Stream::<ClientMsg, ServerMsg>::new(b.try_clone().unwrap(), b, options);
    let mut conn: ClientConn = Box::new(client);
    if let Some(said) = said {
        conn.send(&said).unwrap();
    }
    Far {
        conn,
        held: Held::default(),
        gate,
        writers,
        woken,
    }
}

fn says(minor: u16, state: bool) -> ClientMsg {
    let mut said = hello(cellix_wire::MAJOR, None, (80, 24));
    if let ClientMsg::Hello(hello) = &mut said {
        hello.minor = minor;
        if state {
            hello.caps.state = cellix_wire::state::VERSION;
        }
    }
    said
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < WAIT, "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A window's place in the workspace is its own once its greeting has been written, and the loop
/// is woken for that: until then it's still coming.
#[test]
fn a_window_is_in_once_its_greeting_is_written() {
    let (_dir, mut core) = core();
    let now = Instant::now();
    let mut far = far(&mut core, None, Room::default());
    far.gate.set(Way::Held);
    far.conn.send(&says(cellix_wire::MINOR, false)).unwrap();
    until("its hello is read", || {
        assert!(!core.step(now).ended);
        core.arriving.len() == 1
    });
    core.step(now);
    assert!(core.clients.is_empty(), "nothing has reached it");
    until("woken for its hello", || {
        far.woken.load(Ordering::SeqCst) == 1
    });
    far.gate.set(Way::Open);
    until("woken", || far.woken.load(Ordering::SeqCst) > 1);
    core.step(now);
    assert_eq!((core.arriving.len(), core.clients.len()), (0, 1));
}

/// Nothing is made for a window that's behind, and it misses nothing: as it has read what
/// waited, the loop is woken and it's drawn for as things are then, with nothing else happening.
/// The same for one that draws from data.
#[test]
fn one_behind_is_shown_how_things_are_once_it_reads() {
    for state in [false, true] {
        let (_dir, mut core) = core_with_a_file();
        let mut now = Instant::now();
        let mut window = attach(&mut core, (80, 24));
        let mut held = Held::default();
        let mut far = far(&mut core, Some(says(cellix_wire::MINOR, state)), narrow());
        let mut data = StateClient::over(far.conn, (80, 24));
        let screen = |far: &mut Held, data: &mut StateClient| {
            if state {
                data.take();
                text_of(&data.grid)
            } else {
                far.take(&mut data.conn, true);
                text_of(far.mirror.grid())
            }
        };
        until("its first screen", || {
            now += Duration::from_millis(20);
            assert!(!core.step(now).ended);
            held.take(&mut window, true);
            screen(&mut far.held, &mut data).contains("one")
        });
        until("all taken", || {
            now += Duration::from_millis(20);
            core.step(now);
            held.take(&mut window, true);
            screen(&mut far.held, &mut data);
            !core.clients[1].conn.behind() && !core.clients[1].stale
        });
        far.gate.set(Way::Held);
        now += TICK;
        assert!(shows_typed(
            &mut core,
            now,
            &mut window,
            &mut held,
            'z',
            "zone"
        ));
        assert!(core.clients[1].conn.behind(), "state {state}");
        let draws = core.grid_draws;
        now += Duration::from_millis(100);
        assert!(shows_typed(
            &mut core,
            now,
            &mut window,
            &mut held,
            'y',
            "zyone"
        ));
        assert_eq!(core.grid_draws, draws + 1, "for the other alone");
        assert!(core.clients[1].stale, "it's owed one");
        assert!(!screen(&mut far.held, &mut data).contains("zyone"));
        far.woken.store(0, Ordering::SeqCst);
        now += Duration::from_millis(20);
        assert!(now < core.tick_at, "SET-UP: no tick helps it");
        far.gate.set(Way::Open);
        // A turn for each wake and no other: with so narrow a mark its summary alone makes it
        // behind again.
        until("the screen as it is", || {
            if far.woken.swap(0, Ordering::SeqCst) > 0 {
                core.step(now);
            }
            screen(&mut far.held, &mut data).contains("zyone")
        });
    }
}

/// Whatever a window asks for while it's behind is answered, all of it and in order.
#[test]
fn what_is_asked_while_behind_is_answered_in_order() {
    let (_dir, mut core) = core_with_a_file();
    let mut now = Instant::now();
    let mut window = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut far = far(&mut core, Some(says(cellix_wire::MINOR, false)), narrow());
    until("it's in", || {
        core.step(now);
        held.take(&mut window, true);
        core.clients.len() == 2
    });
    far.gate.set(Way::Held);
    for id in 0..50 {
        let request = cellix_wire::files::Request::Upload {
            id,
            name: "../no".into(),
            size: 0,
        };
        far.conn.send(&ClientMsg::Files(request)).unwrap();
    }
    // Behind them, so all were taken once this shows.
    type_in(&mut far.conn, 'q');
    until("all of them taken", || {
        now += Duration::from_millis(20);
        assert!(!core.step(now).ended);
        held.take(&mut window, true);
        text_of(held.mirror.grid()).contains("qone")
    });
    assert!(core.clients[1].conn.behind());
    far.gate.set(Way::Open);
    let mut answered = Vec::new();
    until("every answer", || {
        far.held.take(&mut far.conn, true);
        answered.extend(far.held.said.drain(..).filter_map(|said| match said {
            ServerMsg::Files(cellix_wire::files::Reply::UploadFailed { id, .. }) => Some(id),
            _ => None,
        }));
        answered.len() >= 50
    });
    assert_eq!(answered, (0..50).collect::<Vec<_>>());
}

/// A window that draws from data and goes on asking while it reads nothing: its answers wait for
/// a batch, and count. A few are all answered in order; past what's kept for it, it's let go of,
/// no thread stays for it, and the others go on.
#[test]
fn answers_that_wait_for_one_behind_have_a_limit() {
    for few in [true, false] {
        let (_dir, mut core) = core_with_a_file();
        let mut now = Instant::now();
        let mut window = attach(&mut core, (80, 24));
        let mut held = Held::default();
        let room = Room {
            behind: 1,
            once: 20_000,
            drain: Duration::from_millis(200),
        };
        let far = far(&mut core, Some(says(cellix_wire::MINOR, true)), room);
        let mut data = StateClient::over(far.conn, (80, 24));
        until("it's in and has all", || {
            now += Duration::from_millis(20);
            core.step(now);
            held.take(&mut window, true);
            data.take();
            // It has its start before its snapshot, and before it's let in.
            (core.clients.get(1)).is_some_and(|c| !c.conn.behind() && !c.stale)
                && data.state.started()
        });
        far.gate.set(Way::Held);
        // Something is on its way to it for sure, so no batch takes an answer with it.
        now += TICK;
        let typed = shows_typed(&mut core, now, &mut window, &mut held, 'a', "aone");
        assert!(typed && core.clients[1].conn.behind(), "SET-UP: behind");
        let mut ask = |serials: std::ops::Range<u64>| {
            for serial in serials {
                let act = cellix_wire::state::Act {
                    epoch: data.state.replica.epoch,
                    serial,
                    target: u64::MAX,
                    revision: 0,
                    action: cellix_wire::state::Action::Save,
                };
                // Let go of, it can't be asked any more.
                let _ = data.conn.send(&ClientMsg::Act(act));
            }
        };
        if few {
            ask(1000..1020);
            until("all of them taken, to wait for a batch", || {
                now += Duration::from_millis(20);
                core.step(now);
                let link = core.clients[1].state.as_ref().unwrap();
                link.last_answer() == Some(1019)
            });
            far.gate.set(Way::Open);
            until("every answer", || {
                now += Duration::from_millis(20);
                core.step(now);
                data.take();
                data.replies.iter().filter(|r| r.serial >= 1000).count() >= 20
            });
            let serials: Vec<_> = (data.replies.iter().map(|r| r.serial))
                .filter(|serial| *serial >= 1000)
                .collect();
            assert_eq!(serials, (1000..1020).collect::<Vec<_>>());
            continue;
        }
        let mut from = 1000;
        until("it's let go of", || {
            ask(from..from + 50);
            from += 50;
            // So it's what waits for a batch that is too much, not what the writer has.
            assert!(!core.clients[1].conn.over(room.once / 2));
            now += Duration::from_millis(20);
            assert!(!core.step(now).ended);
            core.clients.len() == 1
        });
        until("no thread stays", || far.writers.count() == 0);
        now += TICK;
        let typed = shows_typed(&mut core, now, &mut window, &mut held, 'z', "azone");
        assert!(typed, "the other goes on");
    }
}

/// What's said to one that asked for a stop reaches it whole, however late it reads, and then
/// its connection ends: why nothing was stopped, or what was and then the goodbye. An older
/// Cellix, which can't read why not, has its connection held open as before, and only then let
/// go; should the server end meanwhile, it's told so.
#[test]
fn what_a_stop_is_told_is_read_late_and_whole() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Case {
        Refused,
        Older,
        OlderThenEnded,
        Stopped,
    }
    for case in [
        Case::Refused,
        Case::Older,
        Case::OlderThenEnded,
        Case::Stopped,
    ] {
        let (_dir, mut core) = core();
        let now = Instant::now();
        let minor = match case {
            Case::Older | Case::OlderThenEnded => cellix_wire::STOP_CHECKED_SINCE - 1,
            Case::Refused | Case::Stopped => cellix_wire::MINOR,
        };
        let mut far = far(&mut core, Some(says(minor, false)), Room::default());
        until("it's in", || {
            assert!(!core.step(now).ended);
            core.clients.len() == 1
        });
        far.gate.set(Way::Held);
        if case == Case::Stopped {
            let asker = Asker::Client(0);
            core.leave_telling(false, false, ByeReason::Shutdown, true, asker)
                .unwrap();
        } else {
            let stop = ClientMsg::Shutdown {
                keep_sessions: false,
                end_unheld: false,
                expect: None,
            };
            far.conn.send(&stop).unwrap();
            until("refused", || {
                assert!(!core.step(now).ended);
                core.clients.is_empty()
            });
        }
        let older = matches!(case, Case::Older | Case::OlderThenEnded);
        assert_eq!(core.lingering.len(), usize::from(older), "{case:?}");
        if case == Case::OlderThenEnded {
            core.end(ByeReason::Shutdown);
        }
        far.gate.set(Way::Open);
        if case == Case::Older {
            until("told", || {
                far.held.take(&mut far.conn, false);
                (far.held.said.iter()).any(|m| matches!(m, ServerMsg::NotStopped { .. }))
            });
            core.step(now + Duration::from_secs(5));
            assert_eq!(core.lingering.len(), 1, "held open");
            assert_eq!(far.writers.count(), 1);
            core.step(now + LINGER + Duration::from_secs(1));
        }
        until("the end", || {
            far.held.take(&mut far.conn, false);
            far.conn.closed()
        });
        let told: Vec<_> = (far.held.said.iter())
            .filter_map(|said| match said {
                ServerMsg::NotStopped { .. } => Some("not stopped"),
                ServerMsg::Ended { .. } => Some("ended"),
                ServerMsg::Bye { .. } => Some("bye"),
                _ => None,
            })
            .collect();
        let expected: &[&str] = match case {
            Case::Refused | Case::Older => &["not stopped"],
            Case::OlderThenEnded => &["not stopped", "bye"],
            Case::Stopped => &["ended", "bye"],
        };
        assert_eq!(told, expected, "{case:?}");
        assert!(far.writers.finish(WAIT), "{case:?}: no thread stays");
    }
}

/// A stop goes by whoever asked for it still being there. One whose writer has failed isn't, so
/// nothing is stopped for it; the same stop by one that's there goes through.
#[test]
fn a_stop_whose_asker_cannot_be_written_to_stops_nothing() {
    for fails in [false, true] {
        let (_dir, mut core) = core();
        core.windows = Some(cellix_agent::route::Windows::unrouted());
        core.showing = Some(Default::default());
        core.jobs = Some(Default::default());
        let far = far(&mut core, None, Room::default());
        let listed = listed_now(&core);
        if fails {
            far.gate.set(Way::Broken);
            let asker = &mut core.greetings[0];
            asker.conn.send(&ServerMsg::Said("a word".into())).unwrap();
            until("its writer has failed", || asker.conn.gone());
        }
        let number = core.greetings[0].number;
        core.stop_asked(number, false, Some(listed));
        assert_eq!(core.step(Instant::now()).ended, !fails);
    }
}
