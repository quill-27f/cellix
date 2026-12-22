//! Frames: a client's grid equals the server's after every one, a scroll sends what came into
//! view, and a picture crosses once per client.

use std::sync::Arc;

use cellix_render::{
    Bitmap, Bounds, Cell, CursorShape, Font, Grid, Icon, Paint, Pixels, Rect, Rgb, Strip, Style,
    TermCursor, UNIT,
};
use cellix_wire::grid::{Mirror, Sender, shift};
use cellix_wire::ledger::{Held, Sent};
use cellix_wire::{ClientConn, ClientMsg, Frame, Pipe, ScrollHint, ServerConn, ServerMsg};

/// A small random number maker, so a failure comes back the same on every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    fn u16(&mut self, n: u16) -> u16 {
        self.below(u64::from(n)) as u16
    }

    fn chance(&mut self, in_: u64) -> bool {
        self.below(in_) == 0
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

const WORDS: [&str; 10] = [
    "fn main() {",
    "héllo",
    "世界",
    "👋 wave",
    "e\u{301}",
    "    let x = 1;",
    "│ ─ ┌",
    "a\tb",
    "",
    "Ω≈ç√",
];

fn style(dice: &mut Dice) -> Style {
    let colours = [
        Rgb(0, 0, 0),
        Rgb(30, 30, 30),
        Rgb(200, 10, 10),
        Rgb(240, 240, 240),
    ];
    Style {
        fg: *dice.pick(&colours),
        bg: *dice.pick(&colours),
        bold: dice.chance(3),
        italic: dice.chance(5),
        underline: dice.chance(7),
        painted: dice.chance(6),
    }
}

/// One of a few pictures, the same bytes for the same id, as ids stand for content.
fn bitmap(id: u64) -> Bitmap {
    let (width, height, kind) = if id.is_multiple_of(2) {
        (3, 2, Pixels::Rgba)
    } else {
        (4, 4, Pixels::Coverage)
    };
    let each = if kind == Pixels::Rgba { 4 } else { 1 };
    let pixels = (0..width * height * each).map(|n| (n as u64 * 31 + id) as u8);
    Bitmap {
        id,
        width,
        height,
        kind,
        pixels: Arc::new(pixels.collect()),
    }
}

fn bounds(dice: &mut Dice, grid: &Grid) -> Bounds {
    Bounds {
        x: dice.below(u64::from(grid.width()) * 64) as i32,
        y: dice.below(u64::from(grid.height()) * 64) as i32,
        w: dice.below(10 * 64) as i32,
        h: dice.below(3 * 64) as i32,
    }
}

fn paint(dice: &mut Dice, grid: &Grid) -> Paint {
    let colour = Rgb(dice.below(256) as u8, 9, 9);
    let at = bounds(dice, grid);
    match dice.below(10) {
        0 => Paint::Text {
            x: at.x,
            y: at.y,
            max_width: at.w,
            text: dice.pick(&WORDS).to_string(),
            color: colour,
            font: Font {
                mono: dice.chance(2),
                bold: dice.chance(2),
                italic: false,
                size: *dice.pick(&[90, 100, 150]),
            },
            align_right: dice.chance(4),
            centred: dice.chance(4),
            underline: dice.chance(4),
            span_centred: dice.chance(4),
        },
        1 => Paint::Panel {
            bounds: at,
            radius: 20,
            fill: Some(colour),
            border: dice.chance(2).then_some(Rgb(1, 2, 3)),
            shadow: dice.chance(3),
            dashed: dice.chance(5),
            inset: dice.chance(5),
        },
        2 => Paint::Wash {
            bounds: at,
            radius: 10,
            color: colour,
            alpha: 80,
            border: None,
        },
        3 => Paint::Hairline {
            bounds: at,
            color: colour,
        },
        4 => Paint::Icon {
            bounds: at,
            icon: *dice.pick(&[Icon::Files, Icon::Search, Icon::Git, Icon::Folder]),
            color: colour,
        },
        5 => Paint::Monogram {
            bounds: at,
            color: colour,
            letter: 'C',
            ground: Rgb(4, 4, 4),
        },
        6 => Paint::Spinner {
            bounds: at,
            color: colour,
            step: dice.chance(2).then_some(dice.below(10) as u8),
        },
        7 => Paint::Corners {
            bounds: at,
            radius: 30,
            color: colour,
            which: dice.below(16) as u8,
        },
        8 => Paint::Strips {
            bounds: at,
            strips: (0..dice.below(5))
                .map(|n| Strip {
                    x: n as u8,
                    y: 3,
                    w: 40,
                    color: colour,
                })
                .collect(),
        },
        _ => Paint::Image {
            bounds: at,
            clip: bounds(dice, grid),
            bitmap: bitmap(dice.below(6)),
            color: colour,
        },
    }
}

fn scribble(dice: &mut Dice, grid: &mut Grid) {
    let (width, height) = (grid.width(), grid.height());
    let y = dice.u16(height);
    let x = dice.u16(width);
    let text = dice.pick(&WORDS).repeat(1 + dice.below(3) as usize);
    let s = style(dice);
    grid.put_str(x, y, &text, s, width);
}

/// A grid with something of everything on it.
fn random_grid(dice: &mut Dice, size: (u16, u16)) -> Grid {
    let mut grid = Grid::new(size.0, size.1, style(dice));
    for _ in 0..dice.below(20) {
        scribble(dice, &mut grid);
    }
    for _ in 0..dice.below(12) {
        let p = paint(dice, &grid);
        grid.paint.push(p);
    }
    meta(dice, &mut grid);
    grid
}

fn meta(dice: &mut Dice, grid: &mut Grid) {
    let (width, height) = (grid.width(), grid.height());
    match dice.below(9) {
        0 => grid.cursor = dice.chance(3).then(|| (dice.u16(width), dice.u16(height))),
        1 => grid.caret = Some(bounds(dice, grid)),
        2 => grid.bands = vec![dice.u16(width), dice.u16(width)],
        3 => grid.edge = dice.chance(2).then_some(Rgb(7, 7, 7)),
        4 => {
            grid.roomy = dice.chance(2);
            grid.row_air = *dice.pick(&[100, 125, 150]);
            grid.foot = 1 + dice.u16(2);
        }
        5 => {
            let from = grid.painted_so_far().saturating_sub(dice.below(4) as usize);
            grid.keep_to_rows(from, dice.u16(height), height);
            grid.row_bands = Some((height - 1, vec![dice.u16(width)]));
        }
        6 => {
            grid.cursor_shape = *dice.pick(&[CursorShape::Bar, CursorShape::Block]);
            grid.cursor_blinks = dice.chance(2);
            grid.term_cursors = vec![TermCursor {
                at: (dice.u16(width), dice.u16(height)),
                on: Cell {
                    symbol: "x".into(),
                    style: style(dice),
                },
                off: Cell {
                    symbol: " ".into(),
                    style: style(dice),
                },
                shape: CursorShape::Underline,
                blinks: true,
            }];
        }
        7 => {
            let (x, y) = (dice.u16(width), dice.u16(height));
            grid.spinner(f32::from(x), y, 0.86, Rgb(0, 200, 0), Style::default());
            grid.turn_to(dice.below(10) as u8);
        }
        _ => {
            grid.cursor_blinks = true;
            grid.cursor = Some((dice.u16(width), dice.u16(height)));
            let (x, y) = (dice.u16(width), dice.u16(height));
            grid.blink_cell(
                x,
                y,
                Cell {
                    symbol: "_".into(),
                    style: Style::default(),
                },
            );
            grid.blink_to(dice.chance(2));
        }
    }
}

/// The next grid the server draws, and the scroll it says it made, if any.
fn edit(dice: &mut Dice, grid: &Grid) -> (Grid, Option<ScrollHint>) {
    let mut next = grid.clone();
    let (width, height) = (next.width(), next.height());
    match dice.below(10) {
        0..=1 => scribble(dice, &mut next),
        2 => {
            let rect = Rect::new(dice.u16(width), dice.u16(height), dice.u16(8), dice.u16(4));
            let s = style(dice);
            next.fill(rect, s);
        }
        3 => {
            if !next.paint.is_empty() && dice.chance(2) {
                let at = dice.below(next.paint.len() as u64) as usize;
                next.paint.remove(at);
            } else {
                let at = dice.below(next.paint.len() as u64 + 1) as usize;
                let p = paint(dice, &next);
                next.insert_paint(at, p);
            }
        }
        4 => meta(dice, &mut next),
        5..=6 => {
            // A scroll as the App makes one: what was in view moves, what comes in is drawn.
            let y = dice.u16(height / 2);
            let h = 2 + dice.u16(height - y - 1).max(1);
            let h = h.min(height - y);
            let x = dice.u16(width / 2);
            let area = Rect::new(x, y, width - x, h);
            let rows = (1 + dice.below(u64::from(h))) as i32 * if dice.chance(2) { 1 } else { -1 };
            let hint = ScrollHint { area, rows };
            shift(&mut next, &hint);
            let rows_in = if rows > 0 {
                area.bottom().saturating_sub(rows as u16)..area.bottom()
            } else {
                area.y..area.y + (-rows) as u16
            };
            for y in rows_in {
                let s = style(dice);
                next.put_str(area.x, y, dice.pick(&WORDS), s, width);
            }
            if dice.chance(2) {
                let p = paint(dice, &next);
                next.paint.push(p);
            }
            return (next, Some(hint));
        }
        7 => {
            // A hint that's wrong about what moved still ends with the same grid.
            let area = Rect::new(0, 0, width, height);
            scribble(dice, &mut next);
            return (next, Some(ScrollHint { area, rows: 1 }));
        }
        8 if dice.chance(3) => {
            let size = (5 + dice.u16(40), 3 + dice.u16(14));
            next = random_grid(dice, size);
        }
        _ => {}
    }
    (next, None)
}

/// A client: its pictures and grid, kept from what comes on its connection.
struct Client {
    conn: ClientConn,
    held: Held,
    mirror: Mirror,
}

impl Client {
    fn take(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        while let Some(msg) = self.conn.try_recv() {
            match msg {
                ServerMsg::ForgetBitmaps(ids) => self.held.forget(&ids),
                ServerMsg::Bitmap(head) => self.held.take(head).unwrap(),
                ServerMsg::Frame(frame) => {
                    frames.push(frame.clone());
                    let seq = self.mirror.apply(frame, &self.held).unwrap();
                    self.conn.send(&ClientMsg::Ack { seq }).unwrap();
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        frames
    }
}

/// The server's side: its record for the client, and the connection.
struct Server {
    conn: ServerConn,
    sender: Sender,
    sent: Sent,
}

impl Server {
    /// Sends what takes the client to `next`, as the server does: what to forget, then the
    /// pictures, then the frame. Returns whether anything was sent.
    fn send(&mut self, next: &Grid, scroll: Option<ScrollHint>) -> bool {
        let Some((frame, heads)) = self.sender.frame(next, scroll, &mut self.sent) else {
            return false;
        };
        let forget = self.sent.take_forget();
        if !forget.is_empty() {
            self.conn.send(&ServerMsg::ForgetBitmaps(forget)).unwrap();
        }
        for head in heads {
            self.conn.send(&ServerMsg::Bitmap(head)).unwrap();
        }
        self.conn.send(&ServerMsg::Frame(frame)).unwrap();
        true
    }
}

fn pair(deflate: bool, budget: usize) -> (Server, Client) {
    let (server, client) = Pipe::pair_deflating(deflate);
    (
        Server {
            conn: server,
            sender: Sender::new(),
            sent: Sent::with_budget(budget, deflate),
        },
        Client {
            conn: client,
            held: Held::new(),
            mirror: Mirror::new(),
        },
    )
}

/// The pictures a grid's paint names have the bytes the server's had.
fn pictures_match(client: &Grid, server: &Grid) {
    for (theirs, ours) in client.paint.iter().zip(&server.paint) {
        if let (Paint::Image { bitmap: a, .. }, Paint::Image { bitmap: b, .. }) = (theirs, ours) {
            assert_eq!(a.pixels, b.pixels, "picture {}", a.id);
        }
    }
}

#[test]
fn a_client_grid_equals_the_server_grid_after_every_frame() {
    // How many frames moved rows first, started from blank, and put paint: each is tried.
    let (mut scrolled, mut whole, mut painted) = (0, 0, 0);
    for seed in 1..=60u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        // A small budget on some runs, so pictures are forgotten and sent again.
        let budget = if seed.is_multiple_of(3) { 40 } else { 1 << 20 };
        let (mut server, mut client) = pair(seed.is_multiple_of(2), budget);
        let size = (5 + dice.u16(40), 3 + dice.u16(14));
        let mut grid = random_grid(&mut dice, size);
        for step in 0..80 {
            let (next, scroll) = edit(&mut dice, &grid);
            let sent = server.send(&next, scroll);
            for frame in client.take() {
                scrolled += usize::from(frame.scroll.is_some());
                whole += usize::from(frame.base == 0);
                painted += usize::from(!frame.paint.put.is_empty());
            }
            assert_eq!(
                client.mirror.grid(),
                &next,
                "seed {seed}, step {step}, sent {sent}"
            );
            pictures_match(client.mirror.grid(), &next);
            if !sent {
                assert_eq!(next, grid, "nothing is sent only when nothing changed");
            }
            grid = next;
            // Now and then the client loses its place and asks for a whole frame.
            if dice.chance(25) {
                server.sender.restart();
                server.sent.clear();
                client.held.clear();
            }
        }
    }
    assert!(
        scrolled > 200 && whole > 100 && painted > 500,
        "{scrolled} {whole} {painted}"
    );
}

#[test]
fn a_frame_for_another_base_is_refused_and_leaves_the_grid_as_it_was() {
    let mut dice = Dice(7);
    let (mut server, mut client) = pair(false, 1 << 20);
    let grid = random_grid(&mut dice, (20, 6));
    server.send(&grid, None);
    client.take();
    let mut next = grid.clone();
    next.put_str(0, 0, "changed", Style::default(), 20);
    let (mut frame, _) = server.sender.frame(&next, None, &mut server.sent).unwrap();
    frame.base += 5;
    let before = client.mirror.grid().clone();
    assert!(client.mirror.apply(frame.clone(), &client.held).is_err());
    assert_eq!(client.mirror.grid(), &before);
    frame.base -= 5;
    frame.runs[0].x = 19;
    assert!(client.mirror.apply(frame, &client.held).is_err());
    assert_eq!(client.mirror.grid(), &before);
}

/// A file in an editor beside a sidebar, scrolled to `first`, with a status bar under it.
fn editor(first: usize) -> Grid {
    let (width, height) = (120, 40);
    let mut grid = Grid::new(width, height, Style::default());
    let side = Style {
        bg: Rgb(20, 20, 20),
        ..Style::default()
    };
    for y in 0..height - 1 {
        grid.put_str(0, y, &format!("src/file_{y}.rs"), side, 30);
        let line = first + y as usize;
        let text = format!(
            "{line:>5}  let value_{line} = compute({line}) + {};",
            line * 7
        );
        grid.put_str(30, y, &text, Style::default(), width);
        grid.paint.push(Paint::Text {
            x: 32 * UNIT,
            y: i32::from(y) * UNIT,
            max_width: 80 * UNIT,
            text: format!("note on line {line}"),
            color: Rgb(100, 100, 100),
            font: Font::default(),
            align_right: false,
            centred: false,
            underline: false,
            span_centred: false,
        });
    }
    grid.put_str(
        0,
        height - 1,
        " main  Ln 1, Col 1  UTF-8",
        Style::default(),
        width,
    );
    grid.paint.push(Paint::Hairline {
        bounds: Bounds::cells(0.0, f32::from(height - 1), f32::from(width), 0.0),
        color: Rgb(60, 60, 60),
    });
    grid
}

#[test]
fn a_scroll_cannot_keep_paint_that_left_the_grid() {
    let (mut server, mut client) = pair(false, 1 << 20);
    let before = editor(0);
    server.send(&before, None);
    client.take();
    let seq = client.mirror.seq();
    let hint = ScrollHint {
        area: Rect::new(30, 0, 90, 39),
        rows: 3,
    };
    let (valid, _) = server
        .sender
        .frame(&editor(3), Some(hint), &mut server.sent)
        .unwrap();
    let count = before.paint.len() as u32;
    for (front, back) in [(count, 0), (0, count), (count - 1, 1)] {
        let mut invalid = valid.clone();
        invalid.paint.keep_front = front;
        invalid.paint.keep_back = back;
        assert_eq!(
            client.mirror.apply(invalid, &client.held),
            Err(cellix_wire::grid::ApplyError::Range)
        );
        assert_eq!(client.mirror.grid(), &before);
        assert_eq!(client.mirror.seq(), seq);
    }
    client.mirror.apply(valid, &client.held).unwrap();
    assert_eq!(client.mirror.grid(), &editor(3));
}

#[test]
fn a_scroll_sends_only_the_rows_that_came_into_view() {
    let (mut server, mut client) = pair(false, 1 << 20);
    server.send(&editor(0), None);
    client.take();
    let area = Rect::new(30, 0, 90, 39);
    let hint = ScrollHint { area, rows: 3 };
    server.send(&editor(3), Some(hint));
    let frames = client.take();
    assert_eq!(client.mirror.grid(), &editor(3));
    let frame = &frames[0];
    assert_eq!(frame.scroll, Some(hint));
    for run in &frame.runs {
        assert!((36..39).contains(&run.y), "row {} came again", run.y);
        assert!(run.x >= 30, "the sidebar stayed");
    }
    assert_eq!(frame.paint.put.len(), 3, "the notes of the three new rows");
    let scrolled = cellix_wire::encode(&ServerMsg::Frame(frame.clone()))
        .unwrap()
        .len();

    // Without the hint every row of the file goes again.
    let mut base = Sender::new();
    let mut sent = Sent::with_budget(1 << 20, false);
    base.frame(&editor(0), None, &mut sent);
    let (plain, _) = base.frame(&editor(3), None, &mut sent).unwrap();
    let unhinted = cellix_wire::encode(&ServerMsg::Frame(plain)).unwrap().len();
    assert!(
        scrolled * 5 < unhinted,
        "{scrolled} bytes with the hint, {unhinted} without"
    );
    assert!(
        scrolled < 3 * 1024,
        "a scroll of three lines took {scrolled} bytes"
    );

    // Back up, the other way.
    server.send(&editor(1), Some(ScrollHint { area, rows: -2 }));
    let frames = client.take();
    assert_eq!(client.mirror.grid(), &editor(1));
    assert!(frames[0].runs.iter().all(|run| run.y < 2));
}

#[test]
fn a_picture_crosses_once_per_client() {
    let picture = |id: u64, x: f32| Paint::Image {
        bounds: Bounds::cells(x, 1.0, 4.0, 2.0),
        clip: Bounds::cells(0.0, 0.0, 40.0, 10.0),
        bitmap: bitmap(id),
        color: Rgb(0, 0, 0),
    };
    let mut grid = Grid::new(40, 10, Style::default());
    grid.paint.push(picture(2, 1.0));
    let mut moved = grid.clone();
    moved.paint[0] = picture(2, 9.0);
    moved.put_str(0, 0, "typing", Style::default(), 40);

    // Two clients each get it once, however often a frame names it.
    for deflate in [false, true] {
        let (mut server, mut client) = pair(deflate, 1 << 20);
        let mut bitmaps = 0;
        for next in [&grid, &moved, &grid, &moved] {
            server.send(next, None);
            while let Some(msg) = client.conn.try_recv() {
                match msg {
                    ServerMsg::Bitmap(head) => {
                        bitmaps += 1;
                        assert_eq!(head.deflated, deflate);
                        client.held.take(head).unwrap();
                    }
                    ServerMsg::Frame(frame) => {
                        client.mirror.apply(frame, &client.held).unwrap();
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
            assert_eq!(client.mirror.grid(), next);
            pictures_match(client.mirror.grid(), next);
        }
        assert_eq!(bitmaps, 1, "sent once to this client");
        assert_eq!(client.held.len(), 1);
    }

    // Past the budget the oldest the frame doesn't name is forgotten, and comes again when
    // a frame names it again.
    let (mut server, mut client) = pair(false, 30);
    let mut other = Grid::new(40, 10, Style::default());
    other.paint.push(picture(1, 1.0));
    let mut seen = Vec::new();
    for next in [&grid, &other, &grid] {
        server.send(next, None);
        while let Some(msg) = client.conn.try_recv() {
            match msg {
                ServerMsg::ForgetBitmaps(ids) => {
                    seen.push(format!("forget {ids:?}"));
                    client.held.forget(&ids);
                }
                ServerMsg::Bitmap(head) => {
                    seen.push(format!("bitmap {}", head.id));
                    client.held.take(head).unwrap();
                }
                ServerMsg::Frame(frame) => {
                    client.mirror.apply(frame, &client.held).unwrap();
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(client.mirror.grid(), next);
        assert!(client.held.bytes() <= 30);
    }
    assert_eq!(
        seen,
        [
            "bitmap 2",
            "forget [2]",
            "bitmap 1",
            "forget [1]",
            "bitmap 2"
        ]
    );
}

#[test]
fn a_picture_that_never_came_is_named_as_missing() {
    let (mut server, mut client) = pair(false, 1 << 20);
    let mut grid = Grid::new(10, 4, Style::default());
    grid.paint.push(Paint::Image {
        bounds: Bounds::cells(1.0, 1.0, 2.0, 2.0),
        clip: Bounds::cells(0.0, 0.0, 10.0, 4.0),
        bitmap: bitmap(4),
        color: Rgb(0, 0, 0),
    });
    let (frame, _heads) = server.sender.frame(&grid, None, &mut server.sent).unwrap();
    assert_eq!(
        client.mirror.apply(frame, &client.held),
        Err(cellix_wire::grid::ApplyError::Missing(4))
    );
}

#[test]
fn an_idle_view_sends_no_frame_until_it_changes_or_restarts() {
    for deflate in [false, true] {
        let (mut server, mut client) = pair(deflate, 1 << 20);
        let grid = editor(0);
        assert!(server.send(&grid, None));
        assert_eq!(client.take().len(), 1);
        let seq = client.mirror.seq();
        for _ in 0..10 {
            assert!(!server.send(&grid, None));
            assert!(client.conn.try_recv().is_none());
        }
        let mut changed = grid.clone();
        changed.cursor = Some((34, 1));
        assert!(server.send(&changed, None));
        assert_eq!(client.take()[0].base, seq);
        assert_eq!(client.mirror.grid(), &changed);
        server.sender.restart();
        server.sent.clear();
        assert!(server.send(&changed, None));
        assert_eq!(client.take()[0].base, 0);
        assert_eq!(client.mirror.grid(), &changed);
    }
}

#[test]
fn a_change_only_to_regions_crosses_the_wire_and_bad_ranges_leave_the_grid_alone() {
    let (mut server, mut client) = pair(true, 1 << 20);
    let mut grid = editor(0);
    grid.clear_regions();
    assert!(server.send(&grid, None));
    client.take();
    let bounds = Bounds::cells(1., 1., 6., 1.);
    grid.tag_since(0, cellix_render::RegionKind::Card, bounds, 37);
    assert!(server.send(&grid, None));
    client.take();
    assert_eq!(client.mirror.grid(), &grid);
    assert!(!server.send(&grid, None));
    let before = grid.clone();
    grid.clear_regions();
    let (frame, _) = server.sender.frame(&grid, None, &mut server.sent).unwrap();
    assert_eq!(frame.regions, Some(Vec::new()));
    let mut bad = frame.clone();
    let mut item = before.regions()[0].clone();
    item.paint.1 = u32::MAX;
    bad.regions = Some(vec![item]);
    assert_eq!(
        client.mirror.apply(bad, &client.held),
        Err(cellix_wire::grid::ApplyError::Range)
    );
    assert_eq!(client.mirror.grid(), &before);
    client.mirror.apply(frame, &client.held).unwrap();
    assert_eq!(client.mirror.grid(), &grid);
}

#[test]
fn a_new_control_does_not_hide_the_known_one_beside_it() {
    let mut grid = editor(0);
    grid.clear_regions();
    let b = Bounds::cells(1., 1., 6., 1.);
    grid.tag_since(0, cellix_render::RegionKind::Card, b, 7);
    grid.tag_since(0, cellix_render::RegionKind::Tab { closable: true }, b, 8);
    let mut server = Sender::new();
    let (frame, _) = server
        .frame(&grid, None, &mut Sent::with_budget(1 << 20, false))
        .unwrap();
    let mut bytes = rmp_serde::to_vec_named(&frame).unwrap();
    let pos = bytes.windows(3).position(|w| w == b"Tab").unwrap();
    bytes[pos..pos + 3].copy_from_slice(b"New");
    let received: Frame = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(received.regions.as_deref(), Some(&grid.regions()[..1]));
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
