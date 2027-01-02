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

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_drops_a_path_at_the_pointer_and_pastes_after_it() {
    #[cfg(feature = "cli-smoke")]
    {
        use cellix_wire::{Dropped, Paste};
        let bench = Bench::new();
        let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&bench.folder])
            .env("HOME", bench.dir.path())
            .env("XDG_CACHE_HOME", bench.dir.path());
        let mut view = offering();
        bench.frame(&mut view);
        let (link, mut child) = bench.slow(&view, 1, Arc::new(AtomicBool::new(false)));
        view.connect(link, None);
        bench.open(&mut view);
        let (y, x) = find(&view, "row 005").unwrap();
        assert!(view.send(&ClientMsg::Drop {
            x: x as f32 + 3.5,
            y: y as f32 + 0.5,
            items: vec![Dropped::Path("two words".into())],
        }));
        assert!(view.send(&ClientMsg::Paste(Paste::Paths(vec![".txt".into()]))));
        view.draw_state();
        assert!(
            rows(&view)[y].contains("rowtwo\\ words.txt 005"),
            "{:?}",
            rows(&view)
        );
        bench.until(&mut view, "both edits accepted", &|v| {
            v.state_pending() == 0
        });
        assert!(rows(&view)[FILE].contains("row 001"));
        assert!(rows(&view)[y].contains("rowtwo\\ words.txt 005"));
        drop(view);
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// The row a file starts on: under its tab and its path.
#[cfg(feature = "cli-smoke")]
const FILE: usize = 2;

/// One frame at 60 Hz: what a scroll or a typed letter may take to reach the window's grid
/// (REVIEW-115's target).
const FRAME: Duration = Duration::from_micros(16_700);

/// A view that offers state, as `CELLIX_STATE=on` makes one.
fn offering() -> CellixView {
    let mut view = CellixView::new(Some("dark".into()), false);
    view.route.offer = cellix_wire::state::VERSION;
    view
}

/// A stand-in link's one direction: how long bytes take to cross it, and how many a second
/// it carries, if it's narrow; and what a loaded machine adds to each answer, which a test
/// isn't told.
#[derive(Clone, Copy, Debug)]
struct Pace {
    delay: Duration,
    rate: Option<u64>,
    stall: Duration,
}

impl Pace {
    const fn slow(ms: u64) -> Self {
        Self {
            delay: Duration::from_millis(ms),
            rate: None,
            stall: Duration::ZERO,
        }
    }

    /// When the last of `n` bytes is on its way, from `start`, and `free` is when the bytes
    /// before them are.
    fn sent(self, free: &mut Instant, start: Instant, n: usize) -> Instant {
        let take = self.rate.map_or(Duration::ZERO, |rate| {
            Duration::from_secs_f64(n as f64 / rate as f64)
        });
        *free = (*free).max(start) + take;
        *free
    }
}

/// Bytes read from `inner` come out as `pace` lets them through.
fn slow_reader(mut inner: impl Read + Send + 'static, pace: Pace) -> SlowRead {
    let (send, receive) = channel();
    thread::spawn(move || {
        let mut buf = vec![0; 64 * 1024];
        let mut free = Instant::now();
        while let Ok(n @ 1..) = inner.read(&mut buf) {
            let sent = pace.sent(&mut free, Instant::now(), n);
            if (send.send((sent + pace.delay + pace.stall, buf[..n].to_vec()))).is_err() {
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

/// Bytes written reach `inner` as `pace` lets them through, and none while `held`.
fn slow_writer(
    mut inner: impl Write + Send + 'static,
    pace: Pace,
    held: Arc<AtomicBool>,
) -> SlowWrite {
    let (send, receive) = channel::<(Instant, Vec<u8>)>();
    thread::spawn(move || {
        let mut free = Instant::now();
        for (at, bytes) in receive {
            let sent = pace.sent(&mut free, at, bytes.len());
            thread::sleep((sent + pace.delay).saturating_duration_since(Instant::now()));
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
    let bench = Bench::new();
    let input = Bench::input;

    // This window's link, slow both ways; what it sends can be held as well.
    let held = Arc::new(AtomicBool::new(false));
    let mut view = offering();
    bench.frame(&mut view);
    let (link, mut child) = bench.slow(&view, 1, held.clone());
    view.connect(link, None);
    bench.open(&mut view);
    // Its pane shows the file from its first row, under its tab and its path.
    assert!(rows(&view)[FILE].contains("row 001"), "{:?}", rows(&view));

    // Five lines of the wheel, three a line, over lines it holds: the next draw shows them,
    // with nothing asked of the server on the way.
    let scrolled = bench.scroll(&mut view);
    eprintln!("the scroll reached the grid in {scrolled:?}");
    assert!(scrolled <= FRAME, "the scroll took {scrolled:?}");
    bench.frame(&mut view);
    assert!(rows(&view)[FILE].contains("row 016"), "{:?}", rows(&view));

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
    bench.frame(&mut other);
    let link = Link::spawn(bench.server(), 2, other.options(false), other.waker()).unwrap();
    other.connect(link, None);
    bench.until(&mut other, "the other window's file", &|v| {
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
    bench.until(&mut other, "the deletion, confirmed", &|v| {
        v.state_pending() == 0 && find(v, "row 020").is_none()
    });

    // Let this window's letter through: the server had taken the deletion first, so its
    // text wins, with no letter in it, in this window as in the other.
    held.store(false, Ordering::SeqCst);
    bench.until(&mut view, "the server's correction", &|v| {
        v.state_pending() == 0 && find(v, "row 020").is_none() && !typed(v)
    });
    let (y, _) = find(&view, "row 019").unwrap();
    assert!(rows(&view)[y + 1].contains("row 021"), "{:?}", rows(&view));
    other.poll(&bench.ctx);
    bench.frame(&mut other);
    assert!(!typed(&other), "{:?}", rows(&other));
    drop(view);
    drop(other);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_keeps_its_place_across_a_slow_reconnect() {
    #[cfg(feature = "cli-smoke")]
    keeps_its_place_across_a_slow_reconnect();
}

/// A state window whose link drops goes on showing what it last drew, stale. Over a new link
/// as slow as the first, it finds the file and the line it was scrolled to again, and it
/// never shows the file's top or an empty pane on the way.
#[cfg(feature = "cli-smoke")]
fn keeps_its_place_across_a_slow_reconnect() {
    let bench = Bench::new();
    let held = Arc::new(AtomicBool::new(false));
    let mut view = offering();
    bench.frame(&mut view);
    let (link, mut first) = bench.slow(&view, 1, held.clone());
    view.connect(link, None);
    bench.open(&mut view);
    bench.scroll(&mut view);
    bench.frame(&mut view);
    // The file's history comes on its own: one heard after the picture was taken changed it.
    bench.until(&mut view, "the file's history", &|v| {
        !rows(v).iter().any(|row| row.contains("Reading…"))
    });
    let before = rows(&view);

    // The link drops: the window stays as it was, marked stale.
    let _ = first.kill();
    let _ = first.wait();
    bench.until(&mut view, "the link's end", &|v| v.stale());
    assert_eq!(rows(&view), before);

    // A new link, as slow. Every frame until the new server's window has drawn its lines
    // shows the place it stood, the line it was scrolled to at the top.
    let (link, mut second) = bench.slow(&view, 2, held);
    view.connect(link, None);
    bench.frame(&mut view);
    bench.until(&mut view, "the file again, drawn from data", &|v| {
        let rows = rows(v);
        assert!(rows[FILE].contains("row 016"), "the place moved: {rows:?}");
        v.drawing_state() && !v.stale()
    });
    bench.until(&mut view, "its lines", &|v| {
        let rows = rows(v);
        assert!(rows[FILE].contains("row 016"), "the place moved: {rows:?}");
        (FILE..rows.len() - 1).all(|y| rows[y].contains(&format!("row {:03}", 16 + y - FILE)))
    });
    let _ = second.kill();
    let _ = second.wait();
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_resizes_from_the_lines_it_holds_over_a_slow_link() {
    #[cfg(feature = "cli-smoke")]
    resizes_over_a_slow_link();
}

/// Made smaller over a link 300 ms slow each way, a state window lays out the lines it holds
/// at the new size within one frame, the line it was scrolled to still at the top. Made taller
/// than it was, it shows at once every line it holds in its place, and the lines below come
/// after the round trip, never a wrong one on the way.
#[cfg(feature = "cli-smoke")]
fn resizes_over_a_slow_link() {
    let bench = Bench::new();
    let mut view = offering();
    bench.frame(&mut view);
    let (link, mut child) = bench.slow(&view, 1, Arc::new(AtomicBool::new(false)));
    view.connect(link, None);
    bench.open(&mut view);
    bench.scroll(&mut view);
    bench.frame(&mut view);
    let tall = rows(&view).len();
    // Each row of the pane shows its own line, or none yet.
    let in_place = |v: &CellixView| {
        let rows = rows(v);
        // A window too small for the file's path starts the file under its tab.
        let first = if rows[1].contains("row ") { 1 } else { FILE };
        for (y, row) in rows.iter().enumerate().take(rows.len() - 1).skip(first) {
            let line = format!("row {:03}", 16 + y - first);
            assert!(
                row.contains(&line) || !row.contains("row "),
                "row {y} isn't {line}: {rows:?}"
            );
        }
        rows
    };

    let resize = |view: &mut CellixView, size| {
        bench.outer.set(Rect::from_min_size(Pos2::ZERO, size));
        let started = Instant::now();
        view.fit(bench.outer.get(), 1., BASE);
        view.draw_state();
        started.elapsed()
    };
    let took = resize(&mut view, vec2(700., 400.));
    let rows = in_place(&view);
    assert!(rows.len() < tall, "{rows:?}");
    assert!(rows[1].contains("row 016"), "{rows:?}");
    assert!(rows[rows.len() - 2].contains("row "), "{rows:?}");
    eprintln!("the smaller window reached the grid in {took:?}");
    assert!(took <= FRAME, "the resize took {took:?}");
    bench.frame(&mut view);
    in_place(&view);

    let took = resize(&mut view, vec2(1050., 1000.));
    let rows = in_place(&view);
    assert!(rows.len() > tall, "{rows:?}");
    assert!(rows[FILE].contains("row 016"), "{rows:?}");
    eprintln!("the taller window reached the grid in {took:?}");
    assert!(took <= FRAME, "the resize took {took:?}");
    bench.until(&mut view, "the lines below", &|v| {
        let rows = in_place(v);
        (FILE..rows.len() - 1).all(|y| rows[y].contains("row "))
    });
    let _ = child.kill();
    let _ = child.wait();
}

/// The cell base the tests' windows are drawn at.
#[cfg(feature = "cli-smoke")]
const BASE: egui::Vec2 = vec2(8., 18.);

/// A folder holding notes.txt, 300 numbered rows, and the built CLI to serve it, with
/// `CELLIX_STATE=on`, as a Desktop window's server.
#[cfg(feature = "cli-smoke")]
struct Bench {
    dir: tempfile::TempDir,
    folder: std::path::PathBuf,
    ctx: Context,
    outer: std::cell::Cell<Rect>,
}

#[cfg(feature = "cli-smoke")]
impl Bench {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("orchard");
        std::fs::create_dir(&folder).unwrap();
        let text: String = (1..=300).map(|n| format!("row {n:03}\n")).collect();
        std::fs::write(folder.join("notes.txt"), &text).unwrap();
        Self {
            dir,
            folder,
            ctx: Context::default(),
            outer: std::cell::Cell::new(Rect::from_min_size(Pos2::ZERO, vec2(1050., 640.))),
        }
    }

    fn server(&self) -> std::process::Command {
        let cli = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/cellix");
        let mut command = std::process::Command::new(cli);
        command
            .args(["attach", "--stdio", "--theme", "dark"])
            .arg(&self.folder)
            .env("HOME", self.dir.path())
            .env("XDG_CACHE_HOME", self.dir.path())
            .env("CELLIX_STATE", "on");
        command
    }

    /// A link to a new server, 300 ms slow each way; what's sent waits too while `held`.
    fn slow(
        &self,
        view: &CellixView,
        generation: u64,
        held: Arc<AtomicBool>,
    ) -> (Link, std::process::Child) {
        Self::paced(view, generation, self.server(), Pace::slow(300), held)
    }

    /// A link to the server `command` starts, at `pace` each way; what's sent waits too while
    /// `held`.
    fn paced(
        view: &CellixView,
        generation: u64,
        mut command: std::process::Command,
        pace: Pace,
        held: Arc<AtomicBool>,
    ) -> (Link, std::process::Child) {
        use std::process::Stdio;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let link = Link::over(
            slow_reader(child.stdout.take().unwrap(), pace),
            slow_writer(child.stdin.take().unwrap(), pace, held),
            generation,
            view.options(false),
            view.waker(),
        );
        (link, child)
    }

    fn frame(&self, view: &mut CellixView) {
        let outer = self.outer.get();
        let mut out = (self.ctx).run_ui(Default::default(), |ui| view.show(ui, outer, BASE));
        out.textures_delta.clear();
    }

    /// Polls and draws `view` until `done`, for at most a minute.
    fn until(&self, view: &mut CellixView, what: &str, done: &dyn Fn(&CellixView) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let heard = view.poll(&self.ctx);
            self.frame(view);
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
    }

    fn input(view: &mut CellixView, events: &[Event]) {
        view.events(events, true, true, (false, Modifiers::NONE));
    }

    /// Opens notes.txt once the server welcomes the view, and waits for it drawn from data.
    fn open(&self, view: &mut CellixView) {
        self.open_file(view, "notes.txt", "row 001");
    }

    /// Opens `name` once the server welcomes the view, and waits for `words` drawn from data.
    fn open_file(&self, view: &mut CellixView, name: &str, words: &str) {
        use cellix_wire::WireCommand;
        self.until(view, "the welcome", &|v| v.welcome().is_some());
        assert!(view.send(&ClientMsg::Command(WireCommand::OpenFile(name.into()))));
        self.until(view, "the file, drawn from data", &|v| {
            v.drawing_state() && find(v, words).is_some()
        });
        assert!(!view.stale());
    }

    /// Five lines of the wheel, three a line, over the pane: row 016 comes to its top. Says
    /// how long the window took to draw it.
    fn scroll(&self, view: &mut CellixView) -> Duration {
        let (y, x) = find(view, "row 005").unwrap();
        let over = at(view, x, y);
        Self::input(view, &[Event::PointerMoved(over)]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0., -5.),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        let started = Instant::now();
        Self::input(view, &[wheel]);
        view.draw_state();
        let took = started.elapsed();
        assert!(rows(view)[FILE].contains("row 016"), "{:?}", rows(view));
        took
    }
}

/// The next message a client sent on `server`.
#[cfg(unix)]
#[track_caller]
fn next(server: &std::os::unix::net::UnixStream) -> ClientMsg {
    loop {
        let read = cellix_wire::read(&mut &*server);
        let Ok(cellix_wire::Incoming::Msg(bytes)) = read else {
            panic!("no message: {read:?}")
        };
        // What it said of being covered (#185) is not these tests'.
        match cellix_wire::decode::<ClientMsg>(&bytes).unwrap() {
            ClientMsg::Covered(_) => {}
            msg => return msg,
        }
    }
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
                minor: 0,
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
            vec![Object::Shell(Box::default())],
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

/// A picture a program placed in the side pane shows once its bitmap comes, even when the
/// bitmap comes after the place and nothing else changes, as a frame's does; until then
/// nothing is drawn there, and once the server forgets the bitmap the picture goes.
#[test]
fn desktop_state_window_shows_a_programs_picture_once_its_bitmap_comes() {
    use cellix_render::{Paint, Pixels};
    use cellix_wire::BitmapHead;
    use cellix_wire::state::program::{Head, Line, Placed, Row, Span};
    use cellix_wire::state::{Change, Delta, ProgramTab};
    use std::os::unix::net::UnixStream;
    const PROGRAM: u64 = 9;
    const PICTURE: u64 = 77;

    let ctx = Context::default();
    let outer = Rect::from_min_size(Pos2::ZERO, vec2(1050., 640.));
    let frame = |view: &mut CellixView| {
        let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, vec2(8., 18.)));
        out.textures_delta.clear();
    };
    let mut view = offering();
    frame(&mut view);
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
    let ClientMsg::Hello(_) = next(&server) else {
        panic!("no hello");
    };
    let send = |server: &mut UnixStream, msgs: &[ServerMsg]| {
        server.write_all(&fake::bytes(msgs)).unwrap();
    };
    // A workspace whose one program is a shell: the window's side pane shows it, and
    // watches it.
    send(
        &mut server,
        &[
            fake::welcome("a"),
            ServerMsg::StateStart(Start {
                version: cellix_wire::state::VERSION,
                epoch: 1,
                kinds: vec!["Shell".into(), "Program".into()],
                minor: 0,
            }),
            ServerMsg::Snapshot(Snapshot {
                epoch: 1,
                seq: 1,
                objects: vec![Object::Shell(Box::new(Shell {
                    revision: 1,
                    programs: vec![ProgramTab {
                        id: PROGRAM,
                        label: "zsh".into(),
                        shell: true,
                        ..ProgramTab::default()
                    }],
                    ..Shell::default()
                }))],
                through: 0,
            }),
        ],
    );
    let poll = |view: &mut CellixView| {
        view.poll(&ctx);
        frame(view);
    };
    // Once the window has taken the shell, what it asked for has been sent.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.route.shown {
        assert!(Instant::now() < deadline, "the window never drew");
        poll(&mut view);
    }
    let generation = loop {
        if let ClientMsg::Watch(watch) = next(&server)
            && watch.id == PROGRAM
        {
            break watch.generation;
        }
    };

    // Its screen, with a picture placed on its first line, and no bitmap yet.
    send(
        &mut server,
        &[ServerMsg::Delta(Delta {
            epoch: 1,
            base: 1,
            seq: 2,
            through: 0,
            changes: vec![
                Change::Program {
                    id: PROGRAM,
                    head: Head {
                        columns: 40,
                        rows: 10,
                        epoch: 1,
                        ..Head::default()
                    },
                },
                Change::Lines {
                    id: PROGRAM,
                    generation,
                    lines: vec![Line {
                        at: 0,
                        row: Row {
                            spans: vec![Span {
                                text: "$ show".into(),
                                ..Span::default()
                            }],
                        },
                    }],
                },
                Change::Pictures {
                    id: PROGRAM,
                    placed: vec![Placed {
                        bitmap: PICTURE,
                        line: 0,
                        column: 8,
                        columns: 4.,
                        rows: 1.,
                        offset: (0., 0.),
                        layer: 0,
                        withheld: None,
                    }],
                },
            ],
        })],
    );
    let picture = |view: &CellixView| {
        view.grid()?.paint.iter().find_map(|paint| match paint {
            Paint::Image { bitmap, .. } if bitmap.id == PICTURE => Some(bitmap.pixels.len()),
            _ => None,
        })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while find(&view, "$ show").is_none() {
        assert!(Instant::now() < deadline, "no screen: {:?}", rows(&view));
        poll(&mut view);
    }
    assert_eq!(picture(&view), None, "drawn before its pixels came");

    // Its bitmap, alone, its pixels in the frame after its header: the next poll draws it.
    let pixels = vec![200; 2 * 2 * 4];
    send(
        &mut server,
        &[ServerMsg::Bitmap(BitmapHead {
            id: PICTURE,
            width: 2,
            height: 2,
            kind: Pixels::Rgba,
            deflated: false,
            encoding: Default::default(),
            bytes: Arc::new(Vec::new()),
        })],
    );
    cellix_wire::write_bytes(&mut server, &pixels).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while picture(&view).is_none() {
        assert!(Instant::now() < deadline, "the picture never showed");
        poll(&mut view);
    }
    assert_eq!(picture(&view), Some(pixels.len()));

    // The server lets it go: so does the window.
    send(&mut server, &[ServerMsg::ForgetBitmaps(vec![PICTURE])]);
    let deadline = Instant::now() + Duration::from_secs(10);
    while picture(&view).is_some() {
        assert!(Instant::now() < deadline, "the picture stayed");
        poll(&mut view);
    }
}

#[test]
#[ignore = "live: a real server and shell, run by harness/x desktop-live"]
fn live_desktop_state_window_draws_a_real_programs_picture() {
    #[cfg(feature = "cli-smoke")]
    draws_a_real_programs_picture();
}

/// A real program's picture in a state Desktop window: a terminal opens in its side pane, the
/// shell in it, typed into from the window, prints a picture in kitty's graphics, and the server's bitmap of
/// it reaches what the window draws, as the frame route's pictures do.
#[cfg(feature = "cli-smoke")]
fn draws_a_real_programs_picture() {
    use cellix_render::Paint;
    use std::process::Stdio;
    let bench = Bench::new();
    let input = Bench::input;
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let typed = |view: &mut CellixView, text: &str| {
        input(view, &[Event::Text(text.into())]);
        input(view, &[key(egui::Key::Enter, Modifiers::NONE)]);
    };
    let mut view = offering();
    bench.frame(&mut view);
    // A plain shell, so nothing asks to set up a new user's shell first.
    let mut child = (bench.server())
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let link = Link::over(
        child.stdout.take().unwrap(),
        child.stdin.take().unwrap(),
        1,
        view.options(false),
        view.waker(),
    );
    view.connect(link, None);
    bench.until(&mut view, "the window drawn from data", &|v| {
        v.drawing_state()
    });

    // A terminal, opened as Desktop's own controls open one: the state window's palette
    // lists only what edits a file.
    assert!(view.send(&ClientMsg::Command(cellix_wire::WireCommand::Run(
        "Terminal: New Terminal".into()
    ))));
    // A press in it gives it the window's keys, and they reach the shell: the words come
    // back once, from the shell.
    bench.until(&mut view, "the shell", &|v| find(v, "$").is_some());
    let (y, x) = find(&view, "$").unwrap();
    let over = at(&view, x, y);
    for pressed in [true, false] {
        input(
            &mut view,
            &[
                Event::PointerMoved(over),
                Event::PointerButton {
                    pos: over,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    typed(&mut view, "echo rea''dy");
    bench.until(&mut view, "the shell's answer", &|v| {
        find(v, "ready").is_some()
    });
    assert!(view.drawing_state(), "still on the state route");

    // Two by two pixels, RGB, shown where the cursor is.
    typed(
        &mut view,
        "printf '\\033_Ga=T,f=24,s=2,v=2,i=5,q=2;yMjIyMjIyMjIyMjI\\033\\\\'; echo sho''wn",
    );
    let picture = |view: &CellixView| {
        (view.grid()?.paint.iter()).find_map(|paint| match paint {
            Paint::Image { bitmap, .. } if !bitmap.pixels.is_empty() => Some(bitmap.pixels.len()),
            _ => None,
        })
    };
    bench.until(&mut view, "the picture", &|v| {
        find(v, "shown").is_some() && picture(v).is_some()
    });
    assert_eq!(picture(&view), Some(2 * 2 * 4), "its pixels, as RGBA");
    assert!(view.drawing_state());
    drop(view);
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_takes_its_pointer_from_the_window_at_once() {
    #[cfg(feature = "cli-smoke")]
    takes_its_pointer_from_the_window();
}

/// The pointer over a state window is the shape the window says for where the mouse is: text
/// over the file's words, a hand over its tab and the tree's row. It changes as the mouse
/// moves, with no round trip, over a link 300 ms slow each way.
#[cfg(feature = "cli-smoke")]
fn takes_its_pointer_from_the_window() {
    use cellix_wire::Pointer;
    let bench = Bench::new();
    let mut view = offering();
    bench.frame(&mut view);
    let (link, mut child) = bench.slow(&view, 1, Arc::new(AtomicBool::new(false)));
    view.connect(link, None);
    bench.open(&mut view);
    let hover = |view: &mut CellixView, words: &str| {
        let (y, x) = find(view, words).unwrap();
        let over = at(view, x, y);
        Bench::input(view, &[Event::PointerMoved(over)]);
        view.pointer()
    };
    assert_eq!(
        hover(&mut view, "row 005"),
        Pointer::Text,
        "over the file's words"
    );
    assert_eq!(
        hover(&mut view, "notes.tx×"),
        Pointer::Pointer,
        "over its tab"
    );
    assert_eq!(hover(&mut view, "row 007"), Pointer::Text, "and back");
    drop(view);
    let _ = child.kill();
    let _ = child.wait();
}

/// The stand-in links #111 is measured over: 100 ms each way at 1 Mbit/s, and 300 ms each way
/// at 256 kbit/s.
#[cfg(feature = "cli-smoke")]
const PACES: [Pace; 2] = [
    Pace {
        delay: Duration::from_millis(100),
        rate: Some(125_000),
        stall: Duration::ZERO,
    },
    Pace {
        delay: Duration::from_millis(300),
        rate: Some(32_000),
        stall: Duration::ZERO,
    },
];

/// The 100 ms link on a loaded machine: each answer comes 600 ms later than the link alone
/// would bring it, as a server and a view sharing a busy machine with a verify were seen to.
#[cfg(feature = "cli-smoke")]
const LOADED: Pace = Pace {
    stall: Duration::from_millis(600),
    ..PACES[0]
};

/// Rows between the tab row and the status row that show a line the window doesn't hold.
fn waiting(view: &CellixView) -> usize {
    let rows = rows(view);
    rows.get(1..rows.len().saturating_sub(1)).map_or(0, |rows| {
        rows.iter().filter(|row| row.contains('…')).count()
    })
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_state_window_keeps_up_with_a_fast_wheel_run_over_a_slow_narrow_link() {
    #[cfg(feature = "cli-smoke")]
    keeps_up_with_a_fast_wheel_run();
}

/// A quick spin of the wheel from rest, twenty notches a second of three lines each, down a
/// file of 3,000 lines: over each stand-in link the view goes where the notches put it at
/// once, and lines in view wait for the server only at the start, for about a round trip,
/// while the window learns how far ahead to look. None waits after two round trips and half
/// a second, a round trip being what the run saw: the end of its first wait, from rest, as a
/// loaded machine stretches it; never less than two of the link's one-way delays. The spin
/// goes on for three seconds, and a second and a half past that ramp. Before #111's fixes a
/// window that held a screen either side waited for the rest of the run.
#[cfg(feature = "cli-smoke")]
fn keeps_up_with_a_fast_wheel_run() {
    let mut report = Vec::new();
    for pace in PACES.into_iter().chain([LOADED]) {
        let bench = Bench::new();
        let text: String = (1..=3000).map(|n| format!("line {n:04}\n")).collect();
        std::fs::write(bench.folder.join("long.txt"), text).unwrap();
        // Its folder's server runs apart from the link: stopped after the view.
        let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&bench.folder])
            .env("HOME", bench.dir.path())
            .env("XDG_CACHE_HOME", bench.dir.path());
        let mut view = offering();
        bench.frame(&mut view);
        let held = Arc::new(AtomicBool::new(false));
        let (link, mut child) = Bench::paced(&view, 1, bench.server(), pace, held);
        view.connect(link, None);
        bench.open_file(&mut view, "long.txt", "line 0001");
        let (y, x) = find(&view, "line 0005").unwrap();
        let over = at(&view, x, y);
        Bench::input(&mut view, &[Event::PointerMoved(over)]);
        let notch = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0., -1.),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        let started = Instant::now();
        let (mut notches, mut frames, mut late) = (0u32, 0u32, 0u32);
        let (mut since, mut longest, mut stretches) = (None::<Instant>, Duration::ZERO, 0);
        // When each frame waited, from the start, and when the first wait ended.
        let (mut waited, mut first_answer) = (Vec::new(), None::<Duration>);
        let ramp = |first_answer: Option<Duration>| {
            let trip = first_answer.unwrap_or_default().max(pace.delay * 2);
            trip * 2 + Duration::from_millis(500)
        };
        while started.elapsed() < Duration::from_secs(3)
            || started.elapsed() < ramp(first_answer) + Duration::from_millis(1500)
        {
            let tick = Instant::now();
            if u128::from(notches) * 50 <= started.elapsed().as_millis() {
                Bench::input(&mut view, std::slice::from_ref(&notch));
                notches += 1;
            }
            view.poll(&bench.ctx);
            bench.frame(&mut view);
            frames += 1;
            if waiting(&view) > 0 {
                late += 1;
                waited.push(tick - started);
                if since.is_none() {
                    stretches += 1;
                }
                let from = *since.get_or_insert(tick);
                longest = longest.max(tick.elapsed() + (tick - from));
            } else if since.take().is_some() && first_answer.is_none() {
                first_answer = Some(tick - started);
            }
            thread::sleep(FRAME.saturating_sub(tick.elapsed()));
        }
        let ramp = ramp(first_answer);
        let after = waited.iter().filter(|at| **at > ramp).count();
        let top = 1 + 3 * notches;
        bench.until(&mut view, "the run's last lines", &|v| waiting(v) == 0);
        assert!(
            rows(&view)[FILE].contains(&format!("line {top:04}")),
            "{notches} notches: {:?}",
            rows(&view)
        );
        let line = format!(
            "{} ms each way at {} B/s, answers {} ms later: {notches} notches, {frames} frames, \
             {late} with a line waiting, in {stretches} stretches, at most {longest:?} on end, \
             the first ended at {first_answer:?}, {after} after {ramp:?}",
            pace.delay.as_millis(),
            pace.rate.unwrap_or(0),
            pace.stall.as_millis()
        );
        eprintln!("{line}");
        let ok = after == 0;
        report.push((ok, line));
        drop(view);
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(
        report.iter().all(|(ok, _)| *ok),
        "{:#?}",
        report.iter().map(|(_, line)| line).collect::<Vec<_>>()
    );
}

/// Desktop's Compass page follows the server's view by what a summary says anew (#134's 23).
/// The view hands each summary on, so an unchanged one that was on its way when the person
/// closed the page doesn't bring it back; over a new link it follows the server again. While
/// the page is up a picture, a path or a drop is kept from the file, and said.
#[cfg(unix)]
#[test]
fn desktop_state_window_opens_compass_only_by_news_and_keeps_pastes_from_behind_it() {
    use cellix_wire::{Dropped, Input, Key, Mods, Paste, Picture, Summary, WireCommand};
    use std::os::unix::net::UnixStream;
    let ctx = Context::default();
    let mut view = offering();
    let connect = |view: &mut CellixView, generation: u64| {
        let (client, mut server) = UnixStream::pair().unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            generation,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        assert!(matches!(next(&server), ClientMsg::Hello(_)));
        use cellix_wire::state::{Chunk, Head, Tab};
        let shell = Object::Shell(Box::new(Shell {
            revision: 1,
            tabs: vec![Tab {
                id: 7,
                label: "a.txt".into(),
                path: "a.txt".into(),
                ..Tab::default()
            }],
            active: Some(7),
            ..Shell::default()
        }));
        let file = Object::Document {
            id: 7,
            generation: 0,
            head: Head {
                revision: 1,
                lines: 1,
                bytes: 6,
            },
            chunks: vec![Chunk {
                first: 0,
                start: 0,
                text: "target".into(),
            }],
        };
        let compass = Object::Compass(Box::default());
        server
            .write_all(&fake::bytes(&[
                fake::welcome(&"a".repeat(32)),
                ServerMsg::StateStart(Start {
                    version: cellix_wire::state::VERSION,
                    epoch: generation,
                    kinds: vec!["Shell".into(), "Compass".into()],
                    minor: cellix_wire::MINOR,
                }),
                ServerMsg::Snapshot(Snapshot {
                    epoch: generation,
                    seq: 1,
                    objects: vec![shell, file, compass],
                    through: 0,
                }),
            ]))
            .unwrap();
        server
    };
    // Sends a summary, has the view take it, and hands it on as Desktop does.
    let hear = |view: &mut CellixView, server: &mut UnixStream, compass: bool, mark: &str| {
        let summary = Summary {
            compass,
            ..Summary::default()
        };
        server
            .write_all(&fake::bytes(&[
                ServerMsg::Summary(summary),
                ServerMsg::Said(mark.into()),
            ]))
            .unwrap();
        fake::until(view, &ctx, |_, heard| {
            heard.contains(&Heard::Said(mark.into()))
        });
        assert!(view.take_summary().is_some());
    };
    let up = |view: &CellixView| {
        let client = view.route.client.as_ref().unwrap();
        client.window.over().is_some()
    };
    // What reaches the server of `msg`.
    let sent = |view: &mut CellixView, server: &UnixStream, msg: &ClientMsg| {
        let mark = ClientMsg::Command(WireCommand::Say("mark".into()));
        view.send(msg);
        view.send(&mark);
        let mut out = Vec::new();
        loop {
            match next(server) {
                msg if msg == mark => return out,
                msg => out.push(msg),
            }
        }
    };
    let close = ClientMsg::Input(Input::Key {
        key: Key::Char('w'),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        repeat: false,
    });
    let pastes = [
        ClientMsg::Paste(Paste::Paths(vec!["/tmp/a.png".into()])),
        ClientMsg::Paste(Paste::Picture(Picture {
            mime: "image/png".into(),
            bytes: vec![1, 2, 3],
        })),
        ClientMsg::Drop {
            x: 3.0,
            y: 3.0,
            items: vec![Dropped::Path("/tmp/a.png".into())],
        },
    ];
    let mut server = connect(&mut view, 1);
    fake::until(&mut view, &ctx, |v, _| v.route.shown);
    hear(&mut view, &mut server, true, "one");
    assert!(up(&view), "the summary opens it");
    let mut wrong = Vec::new();
    for paste in &pastes {
        let out = sent(&mut view, &server, paste);
        let said = (view.route.client.as_mut()).and_then(|c| c.window.said.take());
        if out.contains(paste) || !said.is_some_and(|s| s.contains("nothing was pasted")) {
            wrong.push(format!("sent from behind the page: {paste:?}"));
        }
    }
    sent(&mut view, &server, &close);
    assert!(!up(&view), "closed here");
    hear(&mut view, &mut server, true, "two");
    if up(&view) {
        wrong.push("a summary with nothing new brought it back".into());
        sent(&mut view, &server, &close);
    }
    view.draw_state();
    let (row, col) = find(&view, "target").unwrap();
    let drop = ClientMsg::Drop {
        x: col as f32 + 0.5,
        y: row as f32 + 0.5,
        items: vec![Dropped::Path("/tmp/a.png".into())],
    };
    for paste in [&pastes[0], &pastes[1], &drop] {
        let out = sent(&mut view, &server, paste);
        assert!(!out.contains(paste), "untargeted paste {out:?}");
        assert!(
            out.iter().any(|msg| match (paste, msg) {
                (
                    ClientMsg::Paste(Paste::Picture(p)),
                    ClientMsg::StorePaste {
                        paste: Paste::Picture(stored),
                        ..
                    },
                ) => p == stored,
                (
                    ClientMsg::Paste(Paste::Paths(_)) | ClientMsg::Drop { .. },
                    ClientMsg::Act(act),
                ) => act.target == 7,
                _ => false,
            }),
            "{paste:?} sent {out:?}"
        );
    }
    hear(&mut view, &mut server, false, "three");
    assert!(!up(&view), "still closed");
    hear(&mut view, &mut server, true, "four");
    assert!(up(&view), "asked for again");
    sent(&mut view, &server, &close);
    let mut server = connect(&mut view, 2);
    fake::until(&mut view, &ctx, |v, _| v.route.shown && v.drawing_state());
    assert!(!up(&view), "nothing of the old link's opens it");
    hear(&mut view, &mut server, true, "five");
    assert!(up(&view), "over a new link it follows the server");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn desktop_counts_reviews_rows_only_where_the_person_sees_them() {
    #[cfg(feature = "cli-smoke")]
    counts_reviews_rows_only_where_seen();
}

/// Desktop's Keep lights only for rows painted where the person sees them, by the rule a
/// frame's dialog stands seen by: painted under a dialog of Desktop's, half out of its clip or
/// without the focus, none count, however long (codex-review on Keep, 3). Then, on a quiet
/// view, it lights by itself after its 300 ms, and nothing is left asking for another paint
/// (4).
#[cfg(feature = "cli-smoke")]
fn counts_reviews_rows_only_where_seen() {
    use cellix_wire::{Input, Key, Mods};
    let bench = Bench::new();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&bench.folder)
            .args(args)
            .status();
        assert!(done.unwrap().success(), "{args:?}");
    };
    std::fs::write(bench.folder.join("notes.txt"), "first\n").unwrap();
    git(&["init", "-q"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "Tester"]);
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "base"]);
    std::fs::write(bench.folder.join("notes.txt"), "second\n").unwrap();
    let mut view = offering();
    bench.frame(&mut view);
    let held = Arc::new(AtomicBool::new(false));
    let (link, mut child) = Bench::paced(&view, 1, bench.server(), Pace::slow(0), held);
    view.connect(link, None);
    bench.open_file(&mut view, "notes.txt", "second");
    let key = |view: &mut CellixView, key: Key, mods: Mods| {
        view.send(&ClientMsg::Input(Input::Key {
            key,
            mods,
            repeat: false,
        }));
    };
    let all = Mods {
        ctrl: true,
        shift: true,
        ..Mods::default()
    };
    // Not on the person's screen from before Review is first painted.
    let unseen = |view: &mut CellixView, how: usize| {
        let outer = bench.outer.get();
        let input = egui::RawInput {
            focused: how != 2,
            ..Default::default()
        };
        let mut out = bench.ctx.run_ui(input, |ui| {
            match how {
                0 => view.cover(true),
                1 => ui.set_clip_rect(Rect::from_min_size(Pos2::ZERO, vec2(1050., 300.))),
                _ => {}
            }
            view.show(ui, outer, BASE);
        });
        out.textures_delta.clear();
    };
    key(&mut view, Key::Char('p'), all);
    for c in "Git: Review Changes".chars() {
        key(&mut view, Key::Char(c), Mods::default());
    }
    key(&mut view, Key::Enter, Mods::default());
    let deadline = Instant::now() + Duration::from_secs(60);
    while find(&view, "Keep").is_none() || find(&view, "Change 1").is_none() {
        view.poll(&bench.ctx);
        unseen(&mut view, 0);
        assert!(Instant::now() < deadline, "{}", rows(&view).join("\n"));
        thread::sleep(Duration::from_millis(10));
    }
    let keeps = |view: &CellixView| {
        let window = &view.route.client.as_ref().unwrap().window;
        window.review.view.ready.borrow().len()
    };
    for how in 0..3 {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            unseen(&mut view, how);
            assert_eq!(keeps(&view), 0, "lit unseen, {how}");
            assert_eq!(view.state_wake(), None, "waits unseen, {how}");
            thread::sleep(Duration::from_millis(10));
        }
    }
    // Seen from here, with nothing coming and nothing pressed: only paints.
    bench.frame(&mut view);
    assert_eq!(keeps(&view), 0, "it starts grey");
    let wake = view.state_wake().expect("it lights by itself");
    thread::sleep(wake.saturating_duration_since(Instant::now()));
    bench.frame(&mut view);
    assert_eq!(keeps(&view), 1, "lit once it has stood");
    assert_eq!(
        view.state_wake(),
        None,
        "and nothing asks for a paint again"
    );
    drop(view);
    let _ = child.kill();
    let _ = child.wait();
}
