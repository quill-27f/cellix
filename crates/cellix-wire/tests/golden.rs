//! The bytes the wire sends for fixed messages and a fixed grid, held against a file checked
//! in for this protocol version, and what this side does with what a newer one sends.
//!
//! A change that alters the bytes needs a version bump: `MINOR` when it only adds, `MAJOR`
//! when it changes or removes. Then `CELLIX_WIRE_BLESS=1` writes the new version's file,
//! and the old one stays, as what that version sent.

use std::path::PathBuf;
use std::sync::Arc;

use cellix_render::{Bitmap, Bounds, Font, Grid, Icon, Paint, Pixels, Rgb, Style, UNIT};
use cellix_wire::grid::{Mirror, Sender};
use cellix_wire::ledger::{Held, Sent};
use cellix_wire::{
    Caps, ClientKind, ClientMsg, Display, Hello, Input, Key, Mods, PaintEdit, ServerMsg, Stream,
    StreamOptions, Summary, TileState, ViewFacts,
};
use serde::Serialize;

/// A grid with text in its cells, words and shapes painted over them, and a picture.
fn golden_grid() -> Grid {
    let mut grid = Grid::new(24, 6, Style::default());
    let code = Style {
        fg: Rgb(212, 212, 212),
        bg: Rgb(30, 30, 30),
        ..Style::default()
    };
    grid.put_str(0, 0, "fn main() { 世界 }", code, 24);
    grid.put_str(0, 5, " main  Ln 1, Col 4", Style::default(), 24);
    grid.cursor = Some((3, 0));
    grid.bands = vec![12];
    grid.paint.push(Paint::Panel {
        bounds: Bounds::cells(2.0, 1.0, 10.0, 3.0),
        radius: 22,
        fill: Some(Rgb(40, 40, 40)),
        border: Some(Rgb(60, 60, 60)),
        shadow: true,
        dashed: false,
        inset: false,
    });
    grid.paint.push(Paint::Text {
        x: 3 * UNIT,
        y: 2 * UNIT,
        max_width: 8 * UNIT,
        text: "Save changes?".into(),
        color: Rgb(230, 230, 230),
        font: Font {
            mono: false,
            bold: true,
            italic: false,
            size: 100,
        },
        align_right: false,
        centred: false,
        underline: false,
        span_centred: false,
    });
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(13.0, 2.0, 0.86, 0.86),
        icon: Icon::Files,
        color: Rgb(200, 200, 200),
    });
    grid.paint.push(Paint::Image {
        bounds: Bounds::cells(14.0, 1.0, 4.0, 2.0),
        clip: Bounds::cells(0.0, 0.0, 24.0, 5.0),
        bitmap: Bitmap {
            id: 0x5eed,
            width: 2,
            height: 1,
            kind: Pixels::Rgba,
            pixels: Arc::new(vec![255, 0, 0, 255, 0, 0, 255, 255]),
        },
        color: Rgb(0, 0, 0),
    });
    grid
}

/// The messages and frames a client is sent and sends, as bytes on the wire.
fn golden_bytes() -> Vec<u8> {
    let mut out = Vec::new();
    let hello = ClientMsg::Hello(Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: "0.0.0".into(),
        client: ClientKind::Test,
        runtime: None,
        display: Display::default(),
        caps: Caps {
            grid_history: true,
            regions: true,
            browser: true,
            ..Caps::default()
        },
    });
    cellix_wire::write(&mut out, &hello, false).unwrap();
    let key = ClientMsg::Input(Input::Key {
        key: Key::Char('x'),
        mods: Mods::default(),
        repeat: false,
    });
    cellix_wire::write(&mut out, &key, false).unwrap();
    let summary = ServerMsg::Summary(Summary {
        title: "golden".into(),
        announce: Some(vec!["ask:1".into()]),
        tile: TileState::Working,
        ..Summary::default()
    });
    cellix_wire::write(&mut out, &summary, false).unwrap();
    let view = ServerMsg::View(ViewFacts {
        transfer: true,
        ..ViewFacts::default()
    });
    cellix_wire::write(&mut out, &view, false).unwrap();
    let mut sender = Sender::new();
    let mut sent = Sent::with_budget(1 << 20, false);
    let setting = ServerMsg::Display(cellix_wire::DisplayChange {
        motion: Some(false),
        font: Some(Default::default()),
        ..Default::default()
    });
    cellix_wire::write(&mut out, &setting, false).unwrap();
    let request = ClientMsg::Profile(cellix_wire::profile::Request::Load { desktop: [42; 32] });
    let reply = ServerMsg::Profile(cellix_wire::profile::Reply::Loaded {
        revision: [7; 32],
        state: vec![0, 1, 255],
    });
    cellix_wire::write(&mut out, &request, false).unwrap();
    cellix_wire::write(&mut out, &reply, false).unwrap();
    let mut grid = golden_grid();
    grid.tag_since(
        0,
        cellix_render::RegionKind::Dialog,
        Bounds::cells(2., 1., 10., 3.),
        123,
    );
    let (frame, heads) = sender.frame(&grid, None, &mut sent).unwrap();
    for head in heads {
        let bytes = head.bytes.clone();
        cellix_wire::write(&mut out, &ServerMsg::Bitmap(head), false).unwrap();
        cellix_wire::write_bytes(&mut out, &bytes).unwrap();
    }
    cellix_wire::write(&mut out, &ServerMsg::Frame(frame), false).unwrap();
    let mut typed = grid.clone();
    typed.put_str(3, 0, "x", Style::default(), 24);
    typed.cursor = Some((4, 0));
    let (frame, _) = sender.frame(&typed, None, &mut sent).unwrap();
    cellix_wire::write(&mut out, &ServerMsg::Frame(frame), false).unwrap();
    out
}

#[test]
fn the_encoding_of_the_golden_grid_is_unchanged() {
    let name = format!("wire-{}.{}.bin", cellix_wire::MAJOR, cellix_wire::MINOR);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(&name);
    let bytes = golden_bytes();
    if std::env::var("CELLIX_WIRE_BLESS").as_deref() == Ok("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
    }
    let held = std::fs::read(&path).unwrap_or_else(|_| {
        panic!("no {name}: a new protocol version is blessed with CELLIX_WIRE_BLESS=1")
    });
    assert!(
        held == bytes,
        "the wire's bytes changed without a version bump ({name}): bump MINOR for an \
         addition, MAJOR for a change, and bless the new version's file"
    );

    // And they read back to the grid they were made from.
    replay(&held, true);
    replay(include_bytes!("golden/wire-1.1.bin"), false);
    replay(include_bytes!("golden/wire-1.2.bin"), true);
    replay(include_bytes!("golden/wire-1.3.bin"), true);
    replay(include_bytes!("golden/wire-1.4.bin"), true);
    replay(include_bytes!("golden/wire-1.5.bin"), true);
    replay(include_bytes!("golden/wire-1.11.bin"), true);
}

fn replay(held: &[u8], regions: bool) {
    let mut rest = held;
    let mut motion = None;
    let mut held_bitmaps = Held::new();
    let mut mirror = Mirror::new();
    while let Ok(cellix_wire::Incoming::Msg(payload)) = cellix_wire::read(&mut rest) {
        let Ok(mut msg) = cellix_wire::decode::<ServerMsg>(&payload) else {
            continue;
        };
        if let ServerMsg::Bitmap(head) = &mut msg {
            let Ok(cellix_wire::Incoming::Bytes(bytes)) = cellix_wire::read(&mut rest) else {
                panic!("a picture's bytes");
            };
            head.bytes = Arc::new(bytes);
        }
        match msg {
            ServerMsg::Display(settings) => motion = settings.motion,
            ServerMsg::Bitmap(head) => held_bitmaps.take(head).unwrap(),
            ServerMsg::Frame(frame) => {
                mirror.apply(frame, &held_bitmaps).unwrap();
            }
            _ => {}
        }
    }
    assert_eq!(motion, regions.then_some(false));
    let mut typed = golden_grid();
    if regions {
        typed.tag_since(
            0,
            cellix_render::RegionKind::Dialog,
            Bounds::cells(2., 1., 10., 3.),
            123,
        );
    }
    typed.put_str(3, 0, "x", Style::default(), 24);
    typed.cursor = Some((4, 0));
    assert_eq!(mirror.grid(), &typed);
}

/// What a newer Cellix might paint.
#[derive(Serialize)]
enum NewerPaint {
    Sparkle { bounds: Bounds, glow: u8 },
}

/// What a newer Cellix might say.
#[derive(Serialize)]
enum NewerServerMsg {
    Confetti { pieces: u32 },
}

fn value<T: Serialize>(item: &T) -> rmpv::Value {
    let bytes = rmp_serde::to_vec_named(item).unwrap();
    rmpv::decode::read_value(&mut &bytes[..]).unwrap()
}

#[test]
fn an_unknown_message_or_paint_from_a_newer_peer_is_skipped() {
    // A message: the client takes it as unknown and reads the next.
    let mut bytes = Vec::new();
    cellix_wire::write(&mut bytes, &NewerServerMsg::Confetti { pieces: 3 }, false).unwrap();
    let Some(cellix_wire::Incoming::Msg(payload)) = cellix_wire::read(&mut &bytes[..]).ok() else {
        panic!("a message");
    };
    assert_eq!(
        cellix_wire::decode::<ServerMsg>(&payload).unwrap(),
        ServerMsg::Unknown
    );
    let after = ServerMsg::Title("after".into());
    cellix_wire::write(&mut bytes, &after, false).unwrap();
    let mut client: Stream<ClientMsg, ServerMsg> = Stream::new(
        std::io::Cursor::new(bytes),
        std::io::sink(),
        StreamOptions::default(),
    );
    let wait = std::time::Duration::from_secs(10);
    assert_eq!(client.recv_timeout(wait), Some(ServerMsg::Unknown));
    assert_eq!(client.recv_timeout(wait), Some(after));

    // A paint item: it costs that item, which draws nothing, and the frame's others stand.
    let mut grid = Grid::new(10, 3, Style::default());
    grid.put_str(0, 0, "kept", Style::default(), 10);
    let words = |text: &str| Paint::Text {
        x: 0,
        y: UNIT,
        max_width: 5 * UNIT,
        text: text.into(),
        color: Rgb(1, 2, 3),
        font: Font::default(),
        align_right: false,
        centred: false,
        underline: false,
        span_centred: false,
    };
    let mut sender = Sender::new();
    let mut sent = Sent::with_budget(1 << 20, false);
    let (mut frame, _) = sender.frame(&grid, None, &mut sent).unwrap();
    frame.paint = PaintEdit {
        keep_front: 0,
        keep_back: 0,
        put: vec![
            value(&words("before")),
            value(&NewerPaint::Sparkle {
                bounds: Bounds::cells(1.0, 1.0, 2.0, 1.0),
                glow: 9,
            }),
            value(&words("after")),
        ],
    };
    let held = Held::new();
    let mut mirror = Mirror::new();
    let bytes = cellix_wire::encode(&ServerMsg::Frame(frame)).unwrap();
    let ServerMsg::Frame(frame) = cellix_wire::decode::<ServerMsg>(&bytes).unwrap() else {
        panic!("a new paint kind must leave the frame readable");
    };
    mirror.apply(frame, &held).unwrap();
    let paint = &mirror.grid().paint;
    assert_eq!(paint.len(), 3, "the unknown item keeps its place");
    assert_eq!(paint[0], words("before"));
    assert!(matches!(&paint[1], Paint::Strips { strips, .. } if strips.is_empty()));
    assert_eq!(paint[2], words("after"));
    assert_eq!(mirror.grid().row_text(0), "kept      ");
}

#[test]
fn an_older_hello_never_opts_a_window_into_web_pages() {
    let mut previous = &include_bytes!("golden/wire-1.2.bin")[..];
    let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut previous).unwrap() else {
        panic!("missing greeting");
    };
    let ClientMsg::Hello(hello) = cellix_wire::decode(&bytes).unwrap() else {
        panic!("missing Hello");
    };
    assert_eq!(hello.minor, 2);
    assert!(hello.caps.regions);
    assert!(!hello.caps.browser);
    assert!(!hello.caps.grid_history);
}
