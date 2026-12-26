//! What the server's frames cost against what the pixel tiers send today, for the same grids
//! drawn by the real App: a file, typing, the caret, the wheel, a page, Review, the palette.
//!
//!   wire_sizes <workspace> [file] [page] [columns] [rows]
//!
//! For each step: the bytes of the wire's messages on a local link and on a remote one
//! (deflated, pictures too), and the bytes `PixelBackend` writes with Unicode placeholders,
//! as Desktop's terminal widget gets them now. Grids are drawn steady, as the server draws a
//! client's (caret shown, spinners at their first step), since the client turns those itself.
//!
//! Both wire streams are decoded and applied to fresh client mirrors. Each step must
//! reconstruct the App's grid before it can contribute a measurement.
//!
//! With `CELLIX_WIRE_FIXTURES=<folder>` it also writes what a client is sent, for clients to
//! be built and tested against without a server: `session.wire`, the local stream of every
//! step in order, and for each step `NN-step.wire`, a whole frame from blank with its
//! pictures. Each is framed messages as on a socket: `cellix_wire::read` them in turn, give
//! `Bitmap`s their bytes and `Held` them, and `Mirror::apply` the frames.

use std::io::Write;
use std::path::PathBuf;

use cellix::App;
use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{FontMeasure, Grid, SoftwareRasterizer};
use cellix_term::{Backend, DEFAULT_QUOTA, PixelBackend, Placement};
use cellix_wire::grid::{Mirror, Sender};
use cellix_wire::ledger::{Held, Sent};
use cellix_wire::{Incoming, Link, Message, ScrollHint, ServerMsg};

/// A Retina terminal's cell, as the snapshot draws.
const CELL: (usize, usize) = (17, 37);

/// One link's side of the server: its frames and pictures, and the bytes they took.
struct Wire {
    sender: Sender,
    sent: Sent,
    deflate: bool,
    encoder: cellix_wire::Encoder,
    decoder: cellix_wire::Decoder,
    mirror: Mirror,
    held: Held,
    /// Just the current step, including bitmap bytes.
    bytes: Vec<u8>,
}

impl Wire {
    fn new(link: Link) -> Self {
        let mut encoder = cellix_wire::Encoder::default();
        encoder.enable_grid_history();
        Self {
            encoder,
            decoder: cellix_wire::Decoder::default(),
            sender: Sender::new(),
            sent: Sent::new(link),
            deflate: link == Link::Remote,
            mirror: Mirror::new(),
            held: Held::new(),
            bytes: Vec::new(),
        }
    }

    /// The bytes that take the client to `grid`, and what the frame held.
    fn send(&mut self, grid: &Grid, scroll: Option<ScrollHint>) -> (usize, String) {
        self.bytes.clear();
        let Some((frame, heads)) = self.sender.frame(grid, scroll, &mut self.sent) else {
            assert_eq!(self.mirror.grid(), grid);
            return (0, "nothing".into());
        };
        let mut out = Vec::new();
        let forget = self.sent.take_forget();
        let mut pictures = 0;
        if !forget.is_empty() {
            cellix_wire::write(&mut out, &ServerMsg::ForgetBitmaps(forget), self.deflate).unwrap();
        }
        for head in heads {
            pictures += 1;
            // As a connection writes it: deflated over a remote link.
            let raw = ServerMsg::Bitmap(head);
            let packed = self.deflate.then(|| raw.packed()).flatten();
            let msg = packed.unwrap_or(raw);
            cellix_wire::write(&mut out, &msg, self.deflate).unwrap();
            cellix_wire::write_bytes(&mut out, msg.trailing().unwrap()).unwrap();
        }
        let cells: usize = frame.runs.iter().map(|run| run.cells.len()).sum();
        let what = format!(
            "{} runs, {cells} cells, {} paint put, meta {}, {pictures} pictures{}",
            frame.runs.len(),
            frame.paint.put.len(),
            if frame.meta.is_some() { "yes" } else { "no" },
            if frame.base == 0 { ", whole" } else { "" },
        );
        self.encoder
            .write(&mut out, &ServerMsg::Frame(frame), self.deflate)
            .unwrap();
        // Count only frames which actually reproduce the App's grid on this link.
        let mut rest = out.as_slice();
        while !rest.is_empty() {
            let Incoming::Msg(payload) = self.decoder.read(&mut rest).unwrap() else {
                panic!("unexpected bitmap data");
            };
            match cellix_wire::decode::<ServerMsg>(&payload).unwrap() {
                ServerMsg::ForgetBitmaps(ids) => self.held.forget(&ids),
                ServerMsg::Bitmap(mut head) => {
                    let Incoming::Bytes(bytes) = cellix_wire::read(&mut rest).unwrap() else {
                        panic!("missing bitmap data");
                    };
                    head.bytes = bytes.into();
                    self.held.take(head).unwrap();
                }
                ServerMsg::Frame(frame) => {
                    self.mirror.apply(frame, &self.held).unwrap();
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(self.mirror.grid(), grid);
        self.bytes = out;
        (self.bytes.len(), what)
    }
}

struct Measure {
    size: (u16, u16),
    local: Wire,
    remote: Wire,
    pixels: PixelBackend<SoftwareRasterizer>,
    shown: Option<Grid>,
    fixtures: Option<(PathBuf, std::fs::File)>,
    steps: usize,
}

impl Measure {
    fn step(&mut self, app: &mut App, label: &str) {
        let mut grid = Grid::new(self.size.0, self.size.1, app.background());
        app.draw(&mut grid);
        // As the server draws a client's: the client blinks and turns these itself.
        grid.blink_to(true);
        grid.turn_to(0);
        let scroll = app
            .take_scroll()
            .map(|(area, rows)| ScrollHint { area, rows });
        let (local, what) = self.local.send(&grid, scroll);
        let (remote, _) = self.remote.send(&grid, scroll);
        let mut out = Vec::new();
        if let (Some(hint), Some(from)) = (scroll, &self.shown) {
            self.pixels
                .scroll(from, &grid, hint.area, hint.rows, &mut out)
                .unwrap();
            self.pixels.settle();
        }
        self.pixels.present(&grid, &mut out).unwrap();
        println!(
            "{label:28} {local:>9} {remote:>9} {:>9}   {what}",
            out.len()
        );
        if let Some((folder, session)) = &mut self.fixtures {
            let mut whole = Wire::new(Link::Local);
            whole.send(&grid, None);
            let name: String = label
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect();
            let file = folder.join(format!("{:02}-{name}.wire", self.steps));
            std::fs::write(file, &whole.bytes).unwrap();
            session.write_all(&self.local.bytes).unwrap();
        }
        self.steps += 1;
        self.shown = Some(grid);
    }
}

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn wheel(app: &mut App, (x, y): (u16, u16), kind: MouseKind) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(args.first().map_or(".", String::as_str))
        .canonicalize()
        .unwrap();
    let file = args
        .get(1)
        .cloned()
        .unwrap_or("crates/cellix/src/main.rs".into());
    let page = args.get(2).cloned().unwrap_or("README.md".into());
    let number =
        |i: usize, default: u16| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(default);
    // 1920 by 1080 device pixels.
    let size = (number(3, 113), number(4, 29));
    let mut app = App::new(root.clone(), size);
    app.set_measure(std::rc::Rc::new(FontMeasure::new(CELL.0, CELL.1)));
    let raster = SoftwareRasterizer::new(CELL.0, CELL.1).expect("fonts");
    let mut m = Measure {
        size,
        local: Wire::new(Link::Local),
        remote: Wire::new(Link::Remote),
        pixels: PixelBackend::new(raster, Placement::Placeholder, DEFAULT_QUOTA),
        shown: None,
        fixtures: std::env::var_os("CELLIX_WIRE_FIXTURES").map(|dir| {
            let folder = PathBuf::from(dir);
            std::fs::create_dir_all(&folder).unwrap();
            let session = std::fs::File::create(folder.join("session.wire")).unwrap();
            (folder, session)
        }),
        steps: 0,
    };
    println!(
        "{} by {} cells of {} by {} px\n{:28} {:>9} {:>9} {:>9}   frame",
        size.0, size.1, CELL.0, CELL.1, "step", "local B", "remote B", "pixels B"
    );
    app.handle(Event::Tick);
    m.step(&mut app, "first frame, empty");
    m.step(&mut app, "idle");
    app.open(&root.join(&file)).unwrap();
    app.handle(Event::Tick);
    m.step(&mut app, &format!("open {file}"));
    // The first redraw may still pick up a change after the file opened.
    m.step(&mut app, "redraw after open");
    for _ in 0..5 {
        key(&mut app, Key::Down);
    }
    m.step(&mut app, "caret down 5");
    key(&mut app, Key::Right);
    m.step(&mut app, "caret right");
    for c in "let".chars() {
        key(&mut app, Key::Char(c));
        m.step(&mut app, &format!("type {c:?}"));
    }
    let middle = (size.0 / 2, size.1 / 2);
    for n in 1..=4 {
        wheel(&mut app, middle, MouseKind::ScrollDown);
        m.step(&mut app, &format!("wheel notch {n}"));
    }
    wheel(&mut app, middle, MouseKind::ScrollUp);
    m.step(&mut app, "wheel back");
    key(&mut app, Key::PageDown);
    m.step(&mut app, "page down");
    app.run(Command::CommandPalette);
    m.step(&mut app, "palette");
    for c in "ope".chars() {
        key(&mut app, Key::Char(c));
        m.step(&mut app, &format!("palette type {c:?}"));
    }
    key(&mut app, Key::Esc);
    m.step(&mut app, "palette closed");
    app.open(&root.join(&page)).unwrap();
    app.handle(Event::Tick);
    m.step(&mut app, &format!("open {page}"));
    for n in 1..=3 {
        wheel(&mut app, middle, MouseKind::ScrollDown);
        m.step(&mut app, &format!("page wheel {n}"));
    }
    key(&mut app, Key::PageDown);
    m.step(&mut app, "page down on the page");
    app.run(Command::OpenDiff);
    app.handle(Event::Tick);
    m.step(&mut app, "review");
    m.step(&mut app, "idle");
    let fresh_local = m.local.sent.total();
    let fresh_remote = m.remote.sent.total();
    println!("pictures held: {fresh_local} B locally, {fresh_remote} B over a remote link");
    // A client attaching now: a whole frame from blank.
    m.local = Wire::new(Link::Local);
    m.remote = Wire::new(Link::Remote);
    m.pixels.invalidate();
    m.shown = None;
    m.step(&mut app, "a client attaching");
}
