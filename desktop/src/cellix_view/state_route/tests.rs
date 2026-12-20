use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use cellix_wire::state::{Object, Shell, Snapshot, Start};
use cellix_wire::{ClientMsg, ServerMsg};
use egui::{Context, Event, Modifiers, Pos2, Rect, vec2};

use crate::cellix_view::{CellixView, Heard, fake};
use crate::wire_link::Link;

/// One frame at 60 Hz: what a scroll or a typed letter may take to reach the window's grid
/// (REVIEW-115's target).
const FRAME: Duration = Duration::from_micros(16_700);

/// A view that offers state, as `CELLIX_STATE=on` makes one.
fn offering() -> CellixView {
    let mut view = CellixView::new(Some("dark".into()), false);
    view.route.offer = cellix_wire::state::VERSION;
    view
}

/// Bytes read from `inner` come out `delay` after they came in.
fn slow_reader(mut inner: impl Read + Send + 'static, delay: Duration) -> SlowRead {
    let (send, receive) = channel();
    thread::spawn(move || {
        let mut buf = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = inner.read(&mut buf) {
            if send
                .send((Instant::now() + delay, buf[..n].to_vec()))
                .is_err()
            {
                break;
            }
        }
    });
    SlowRead {
        receive,
        rest: Vec::new(),
    }
}

struct SlowRead {
    receive: Receiver<(Instant, Vec<u8>)>,
    rest: Vec<u8>,
}

impl Read for SlowRead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.rest.is_empty() {
            let Ok((due, bytes)) = self.receive.recv() else {
                return Ok(0);
            };
            thread::sleep(due.saturating_duration_since(Instant::now()));
            self.rest = bytes;
        }
        let n = out.len().min(self.rest.len());
        out[..n].copy_from_slice(&self.rest[..n]);
        self.rest.drain(..n);
        Ok(n)
    }
}

/// Bytes written reach `inner` `delay` after they were written, and none while `held`.
fn slow_writer(
    mut inner: impl Write + Send + 'static,
    delay: Duration,
    held: Arc<AtomicBool>,
) -> SlowWrite {
    let (send, receive) = channel::<(Instant, Vec<u8>)>();
    thread::spawn(move || {
        for (at, bytes) in receive {
            thread::sleep((at + delay).saturating_duration_since(Instant::now()));
            while held.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(2));
            }
            if inner
                .write_all(&bytes)
                .and_then(|()| inner.flush())
                .is_err()
            {
                break;
            }
        }
    });
    SlowWrite { send }
}

struct SlowWrite {
    send: Sender<(Instant, Vec<u8>)>,
}

impl Write for SlowWrite {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (self.send.send((Instant::now(), buf.to_vec())))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The grid's rows as text.
fn rows(view: &CellixView) -> Vec<String> {
    view.grid()
        .map(|grid| (0..grid.height()).map(|y| grid.row_text(y)).collect())
        .unwrap_or_default()
}

/// Whether the letter typed shows in the view's text, between the tab row and the status
/// row.
fn typed(view: &CellixView) -> bool {
    let rows = rows(view);
    rows.len() > 2 && rows[1..rows.len() - 1].iter().any(|row| row.contains('Q'))
}

/// The middle of the cell at `column`, `row` of the view's grid, in points.
fn at(view: &CellixView, column: usize, row: usize) -> Pos2 {
    let layout = view.layout.unwrap();
    let cell = layout.cell;
    layout.origin
        + vec2(
            (column as f32 + 0.5) * cell.width as f32,
            (row as f32 + 0.5) * cell.row as f32,
        ) / layout.scale
}

/// Where `words` stand in the view's grid: the row, and the column they start at.
fn find(view: &CellixView, words: &str) -> Option<(usize, usize)> {
    rows(view).iter().enumerate().find_map(|(y, row)| {
        let x = row.find(words)?;
        Some((y, row[..x].chars().count()))
    })
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_scrolls_and_echoes_before_its_slow_server_and_takes_its_correction() {
    #[cfg(feature = "cli-smoke")]
    scrolls_and_echoes_before_a_slow_server();
}

/// A state Desktop window over a link that holds each direction back 300 ms, as SSH with
/// 300 ms added does (REVIEW-115): it opens a file from the lines the server sends, scrolls the
/// lines it holds and shows a typed letter within one frame, with no round trip, and the
/// server's correction wins where another window deleted the line under the letter first.
#[cfg(feature = "cli-smoke")]
fn scrolls_and_echoes_before_a_slow_server() {
    use cellix_wire::WireCommand;
    use std::process::{Command, Stdio};
    let delay = Duration::from_millis(300);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let text: String = (1..=300).map(|n| format!("row {n:03}\n")).collect();
    std::fs::write(folder.join("notes.txt"), &text).unwrap();
    let cli = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/cellix");
    let server = || {
        let mut command = Command::new(&cli);
        command
            .args(["attach", "--stdio", "--theme", "dark"])
            .arg(&folder)
            .env("HOME", dir.path())
            .env("XDG_CACHE_HOME", dir.path())
            .env("CELLIX_STATE", "on");
        command
    };
    let ctx = Context::default();
    let outer = Rect::from_min_size(Pos2::ZERO, vec2(1050., 640.));
    let base = vec2(8., 18.);
    let frame = |view: &mut CellixView| {
        let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, base));
        out.textures_delta.clear();
    };
    let until = |view: &mut CellixView, what: &str, done: &dyn Fn(&CellixView) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let heard = view.poll(&ctx);
            frame(view);
            if done(view) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{what} never came: {heard:?}\n{}",
                rows(view).join("\n")
            );
            thread::sleep(Duration::from_millis(10));
        }
    };
    let input = |view: &mut CellixView, events: &[Event]| {
        view.events(events, true, true, (false, Modifiers::NONE));
    };

    // This window's link, slow both ways; what it sends can be held as well.
    let mut child = server()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let held = Arc::new(AtomicBool::new(false));
    let mut view = offering();
    frame(&mut view);
    let link = Link::over(
        slow_reader(child.stdout.take().unwrap(), delay),
        slow_writer(child.stdin.take().unwrap(), delay, held.clone()),
        1,
        view.options(false),
        view.waker(),
    );
    view.connect(link, None);
    until(&mut view, "the welcome", &|v| v.welcome().is_some());
    assert!(view.send(&ClientMsg::Command(WireCommand::OpenFile(
        "notes.txt".into()
    ))));
    until(&mut view, "the file, drawn from data", &|v| {
        v.drawing_state() && find(v, "row 001").is_some()
    });
    assert!(!view.stale());
    // Its pane shows the file from its second row, under the tabs.
    assert!(rows(&view)[1].contains("row 001"), "{:?}", rows(&view));

    // Five lines of the wheel, three a line, over lines it holds: the next draw shows them,
    // with nothing asked of the server on the way.
    let (y, x) = find(&view, "row 005").unwrap();
    let over = at(&view, x, y);
    input(&mut view, &[Event::PointerMoved(over)]);
    let wheel = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0., -5.),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    };
    let started = Instant::now();
    input(&mut view, &[wheel]);
    view.draw_state();
    let scrolled = started.elapsed();
    assert!(rows(&view)[1].contains("row 016"), "{:?}", rows(&view));
    eprintln!("the scroll reached the grid in {scrolled:?}");
    assert!(scrolled <= FRAME, "the scroll took {scrolled:?}");
    frame(&mut view);
    assert!(rows(&view)[1].contains("row 016"), "{:?}", rows(&view));

    // A letter typed inside a line shows at once, though nothing it sends gets through.
    let (y, x) = find(&view, "row 020").unwrap();
    let pos = at(&view, x + 3, y);
    let press = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    input(&mut view, &[press(true), press(false)]);
    held.store(true, Ordering::SeqCst);
    let started = Instant::now();
    input(&mut view, &[Event::Text("Q".into())]);
    view.draw_state();
    let echoed = started.elapsed();
    assert!(rows(&view)[y].contains("rowQ 020"), "{:?}", rows(&view));
    eprintln!("the letter reached the grid in {echoed:?}");
    assert!(echoed <= FRAME, "the echo took {echoed:?}");
    assert_eq!(view.state_pending(), 1);

    // Meanwhile another window, on a fast link, deletes that whole line.
    let mut other = offering();
    frame(&mut other);
    let link = Link::spawn(server(), 2, other.options(false), other.waker()).unwrap();
    other.connect(link, None);
    until(&mut other, "the other window's file", &|v| {
        v.drawing_state() && find(v, "row 020").is_some()
    });
    let (oy, ox) = find(&other, "row 020").unwrap();
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let pos = at(&other, ox, oy);
    let press = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    input(&mut other, &[press(true), press(false)]);
    input(
        &mut other,
        &[
            key(egui::Key::ArrowDown, Modifiers::SHIFT),
            key(egui::Key::Backspace, Modifiers::NONE),
        ],
    );
    until(&mut other, "the deletion, confirmed", &|v| {
        v.state_pending() == 0 && find(v, "row 020").is_none()
    });

    // Let this window's letter through: the server had taken the deletion first, so its
    // text wins, with no letter in it, in this window as in the other.
    held.store(false, Ordering::SeqCst);
    until(&mut view, "the server's correction", &|v| {
        v.state_pending() == 0 && find(v, "row 020").is_none() && !typed(v)
    });
    let (y, _) = find(&view, "row 019").unwrap();
    assert!(rows(&view)[y + 1].contains("row 021"), "{:?}", rows(&view));
    other.poll(&ctx);
    frame(&mut other);
    assert!(!typed(&other), "{:?}", rows(&other));
    drop(view);
    drop(other);
    let _ = child.kill();
    let _ = child.wait();
}

/// The next message a client sent on `server`.
#[cfg(unix)]
#[track_caller]
fn next(server: &std::os::unix::net::UnixStream) -> ClientMsg {
    let read = cellix_wire::read(&mut &*server);
    let Ok(cellix_wire::Incoming::Msg(bytes)) = read else {
        panic!("no message: {read:?}")
    };
    cellix_wire::decode::<ClientMsg>(&bytes).unwrap()
}

/// A snapshot this view can't read is asked for again; a second one in a row sends it back
/// to frames: the holder hears so, and the next Hello offers no state.
#[test]
fn desktop_state_view_goes_back_to_frames_after_two_unreadable_snapshots() {
    use std::os::unix::net::UnixStream;
    let ctx = Context::default();
    let mut view = offering();
    let (client, mut server) = UnixStream::pair().unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let link = Link::over(
        client.try_clone().unwrap(),
        client,
        1,
        view.options(false),
        view.waker(),
    );
    view.connect(link, None);
    let ClientMsg::Hello(hello) = next(&server) else {
        panic!("no hello");
    };
    assert_eq!(hello.caps.state, cellix_wire::state::VERSION);
    let snapshot = |seq, objects| {
        ServerMsg::Snapshot(Snapshot {
            epoch: 1,
            seq,
            objects,
            through: 0,
        })
    };
    let unknown = || vec![Object::Unknown(cellix_wire::rmpv::Value::from("Fold"))];
    server
        .write_all(&fake::bytes(&[
            fake::welcome(&"a".repeat(32)),
            ServerMsg::StateStart(Start {
                version: cellix_wire::state::VERSION,
                epoch: 1,
                kinds: vec!["Shell".into()],
            }),
            snapshot(1, unknown()),
        ]))
        .unwrap();
    let heard = fake::until(&mut view, &ctx, |v, _| {
        v.route
            .client
            .as_ref()
            .is_some_and(|c| !c.problems.is_empty())
    });
    assert!(!heard.contains(&Heard::FramesOnly));
    assert!(matches!(next(&server), ClientMsg::Resync(_)));
    server
        .write_all(&fake::bytes(&[snapshot(
            2,
            vec![Object::Shell(Shell::default())],
        )]))
        .unwrap();
    fake::until(&mut view, &ctx, |v, _| v.route.shown);
    assert_eq!(next(&server), ClientMsg::Applied { seq: 2 });
    assert!(!view.stale());

    server
        .write_all(&fake::bytes(&[
            snapshot(3, unknown()),
            snapshot(4, unknown()),
        ]))
        .unwrap();
    let heard = fake::until(&mut view, &ctx, |_, heard| {
        heard.contains(&Heard::FramesOnly)
    });
    assert!(heard.contains(&Heard::FramesOnly));
    assert!(!view.drawing_state());

    // Connected again, it offers frames only.
    let (client, again) = UnixStream::pair().unwrap();
    again
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let link = Link::over(
        client.try_clone().unwrap(),
        client,
        2,
        view.options(false),
        view.waker(),
    );
    view.connect(link, None);
    let ClientMsg::Hello(hello) = next(&again) else {
        panic!("no hello");
    };
    assert_eq!(hello.caps.state, 0);
}
