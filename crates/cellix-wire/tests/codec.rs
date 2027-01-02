//! Messages through the real codec: framing, deflating, armor, the pipe and the stream, and
//! what a newer peer sends that this side doesn't know.

use std::sync::Arc;
use std::time::Duration;

use cellix_render::{
    Bitmap, Bounds, Cell, CursorShape, Font, Grid, Icon, Paint, Pixels, Rgb, Style, TermCursor,
};
use cellix_wire::{
    AboveTab, AgentRow, BarPlace, BitmapHead, ByeReason, Caps, Chrome, ClientKind, ClientMsg, Conn,
    Display, DisplayChange, Dropped, FileItem, Forward, Hello, InboxItem, InboxKind, InboxTarget,
    Incoming, Input, Key, Link, Mods, MouseKind, NotifyKind, Paste, Picture, Pipe, Pointer,
    QuitResult, QuitState, RefuseReason, Refused, ServerMsg, StatusItems, StatusRoom, Stream,
    StreamOptions, Summary, Tier, TileState, Urgency, ViewFacts, Welcome, WireCommand,
    WorkspaceAsk, armor, frame,
};
use serde::{Deserialize, Serialize};

fn hello() -> Hello {
    Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: "0.37.0".into(),
        client: ClientKind::Desktop,
        runtime: Some("0123456789abcdef0123456789abcdef".into()),
        display: Display {
            cols: 200,
            rows: 60,
            cell: Some((18, 36)),
            scale: 2.0,
            interface_size: 110,
            smooth: Some(true),
            cursor_blink: Some(false),
            notify: Some(true),
            keyboard: Some(cellix_wire::Keyboard {
                mac: true,
                ..Default::default()
            }),
            motion: Some(false),
            font: Some(Default::default()),
            rows_tall: 1.5,
            tier: Tier::Desktop,
            light: Some(false),
            background: Some(Rgb(30, 30, 30)),
            theme: Some("auto".into()),
            link: Link::Remote,
            wheel_lines: 3,
            machine: Some("studio".into()),
            window: Some(7),
        },
        caps: Caps {
            grid_history: true,
            regions: true,
            browser: true,
            bitmaps: true,
            clipboard_read: true,
            files: true,
            state: cellix_wire::state::VERSION,
            acks_shown: true,
            list_answers: true,
            covers: true,
        },
    }
}

fn inbox_item() -> InboxItem {
    InboxItem {
        kind: InboxKind::Permission,
        key: "ask:1".into(),
        title: "Claude Code asks to run cargo".into(),
        detail: "api-server".into(),
        ago_ms: 1200,
        target: InboxTarget::Session("Claude Code".into()),
        answerable: true,
        folder: "/home/me/api".into(),
        place: "api".into(),
        here: false,
        occurrence: 7,
        words: Vec::new(),
        allow_once: false,
        reject_once: false,
    }
}

fn client_messages() -> Vec<ClientMsg> {
    let mods = Mods {
        ctrl: true,
        alt: false,
        shift: true,
        cmd: true,
    };
    vec![
        ClientMsg::Hello(hello()),
        ClientMsg::Input(Input::Key {
            key: Key::Char('j'),
            mods,
            repeat: true,
        }),
        ClientMsg::Input(Input::Key {
            key: Key::F(12),
            mods: Mods::default(),
            repeat: false,
        }),
        ClientMsg::Input(Input::Text("héllo 👋".into())),
        ClientMsg::Input(Input::Mouse {
            steps: 1,
            kind: MouseKind::ScrollDown,
            x: 12.25,
            y: 3.5,
            mods,
        }),
        ClientMsg::Resize(Display::default()),
        ClientMsg::Focus(true),
        ClientMsg::Look {
            light: true,
            background: Rgb(255, 255, 255),
        },
        ClientMsg::Paste(Paste::Text("pasted\ntext".into())),
        ClientMsg::Paste(Paste::Picture(Picture {
            mime: "image/png".into(),
            bytes: vec![0x89, b'P', b'N', b'G', 0, 255],
        })),
        ClientMsg::Paste(Paste::Files(vec![FileItem {
            name: "a.pdf".into(),
            bytes: vec![1, 2, 3],
        }])),
        ClientMsg::Paste(Paste::Paths(vec!["/tmp/a.png".into()])),
        ClientMsg::Drop {
            x: 1.5,
            y: 2.0,
            items: vec![
                Dropped::Path("/tmp/b".into()),
                Dropped::File(FileItem {
                    name: "c".into(),
                    bytes: vec![9; 40],
                }),
                Dropped::Text("words".into()),
            ],
        },
        ClientMsg::ClipboardAnswer {
            id: 7,
            picture: None,
        },
        ClientMsg::Transfer("\x1b]5113;ac=send\x1b\\".into()),
        ClientMsg::Forwards(vec![Forward {
            remote: 5173,
            local: 51001,
        }]),
        ClientMsg::Chrome(Chrome {
            bar: BarPlace::SharedRow { left: 2, right: 30 },
            above: Some(AboveTab::Notifications),
            workspaces: 3,
            inbox_shared: vec![inbox_item()],
            agents_column: Some(24),
            front: true,
        }),
        ClientMsg::Command(WireCommand::ShowCompass(true)),
        ClientMsg::Command(WireCommand::Shortcut("Edit: Copy".into())),
        ClientMsg::Command(WireCommand::Keyboard(Default::default())),
        ClientMsg::Command(WireCommand::Imported(None)),
        ClientMsg::Command(WireCommand::OpenSettings(
            cellix_wire::SettingsScope::Machine,
        )),
        ClientMsg::Command(WireCommand::Answer {
            key: "ask:1".into(),
            allow: false,
        }),
        ClientMsg::Command(WireCommand::OpenFile("src/main.rs".into())),
        ClientMsg::Command(WireCommand::Run("CommandPalette".into())),
        ClientMsg::Command(WireCommand::StartAgent("claude".into())),
        ClientMsg::Command(WireCommand::KeepKeysInFile),
        // A press on what the window showed, by occurrence (1.34).
        ClientMsg::Command(WireCommand::DismissShown {
            key: "done:a".into(),
            occurrence: 7,
        }),
        ClientMsg::Command(WireCommand::ClearShown(vec![("done:b".into(), 9)])),
        ClientMsg::Ack { seq: 41 },
        ClientMsg::Seen { dialog: 7, ms: 320 },
        ClientMsg::Covered(true),
        ClientMsg::Covered(false),
        ClientMsg::Redraw,
        ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        },
        ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: true,
            expect: None,
        },
        ClientMsg::Shutdown {
            keep_sessions: false,
            end_unheld: false,
            expect: Some("00c0ffee".into()),
        },
    ]
}

fn summary() -> Summary {
    Summary {
        memory_short: None,
        announce: Some(vec!["ask:1".into()]),
        title: "api".into(),
        folder: "/home/me/api".into(),
        branch: Some("main".into()),
        tile: TileState::Done { ago_ms: 5000 },
        agents: vec![AgentRow {
            icon: Icon::Files,
            name: "Claude Code".into(),
            urgency: Urgency::NeedsYou,
            ago_ms: Some(300),
            detail: "Run cargo test?".into(),
            session: "s1".into(),
            parent: None,
            hangs: Some(1),
            leads: None,
            folded: Some(true),
            heading: false,
        }],
        inbox: vec![inbox_item()],
        stopped: 2,
        asking: true,
        status: StatusRoom {
            tail: Some(150),
            full: 80,
        },
        quit: QuitState {
            can_keep: true,
            has_jobs: true,
            dirty: false,
            result: QuitResult::Pending,
            ..QuitState::default()
        },
        compass: true,
        version: "0.37.0".into(),
        context: Some(83),
        changes: true,
        others: vec![cellix_wire::Elsewhere {
            view: 2,
            kind: ClientKind::Desktop,
            machine: Some("studio".into()),
        }],
    }
}

fn server_messages() -> Vec<ServerMsg> {
    vec![
        ServerMsg::Welcome(Welcome {
            major: 1,
            minor: 0,
            version: "0.37.0".into(),
            runtime: "0123456789abcdef0123456789abcdef".into(),
            view: 2,
            folder: "/home/me/api".into(),
        }),
        ServerMsg::Refused(Refused {
            reason: RefuseReason::TooNew,
            major: 1,
            minor: 0,
            version: "0.37.0".into(),
        }),
        ServerMsg::Bitmap(BitmapHead {
            id: 99,
            width: 2,
            height: 1,
            kind: Pixels::Rgba,
            deflated: false,
            encoding: Default::default(),
            bytes: Arc::new(vec![1, 2, 3, 4, 5, 6, 7, 8]),
        }),
        ServerMsg::ForgetBitmaps(vec![1, 2, 3]),
        ServerMsg::Pointer(Pointer::EwResize),
        ServerMsg::Title("api — Cellix".into()),
        ServerMsg::Clipboard("copied".into()),
        ServerMsg::ReadClipboard { id: 7 },
        ServerMsg::Notify {
            title: "Claude Code".into(),
            body: "finished".into(),
            kind: NotifyKind::News,
        },
        ServerMsg::Summary(summary()),
        ServerMsg::Transfer("packet".into()),
        ServerMsg::StopForward(5173),
        ServerMsg::Said("Saved".into()),
        ServerMsg::Workspace(WorkspaceAsk::ScheduleBrief(
            "/home/me/api".into(),
            "abc".into(),
            vec!["7".into()],
        )),
        ServerMsg::Workspace(WorkspaceAsk::Above(AboveTab::Projects)),
        ServerMsg::Display(DisplayChange {
            smooth: Some(false),
            motion: Some(true),
            rows_tall: Some(1.25),
            interface_size: None,
            open_settings: Some(true),
            keyboard: Some(Default::default()),
            notify: Some(true),
            import_vscode: Some(true),
            font: Some(Default::default()),
        }),
        ServerMsg::View(ViewFacts {
            shortcut_actions: true,
            recording_shortcut: false,
            status_paint: (10, 24),
            status_items: StatusItems {
                workspaces: Some((0, 30)),
                compass: Some((80, 92)),
                bell: Some((94, 97)),
                tail: Some(80),
                full: 120,
            },
            agents_layout: true,
            agents_rail: 3,
            rail_width: 6,
            layout_session: Some("s1".into()),
            overlay_open: true,
            settling: vec!["pages".into()],
            transfer: true,
        }),
        ServerMsg::Bye {
            reason: ByeReason::Upgrading,
        },
        ServerMsg::Staying {
            ending: vec!["Claude Code's conversation in api".into()],
        },
        ServerMsg::Ended {
            ended: vec!["Codex".into(), "Terminal".into()],
        },
    ]
}

/// `came` is what was `sent`. A picture's bytes are deflated by a connection that deflates, as it
/// writes them (#411): it comes saying so, and they inflate to those that were sent.
fn came_as_sent(came: Option<ServerMsg>, sent: ServerMsg, deflate: bool) {
    match (came, sent) {
        (Some(ServerMsg::Bitmap(mut came)), ServerMsg::Bitmap(sent)) if deflate => {
            assert!(came.deflated, "{came:?}");
            came.deflated = false;
            came.bytes = Arc::new(cellix_wire::inflate(&came.bytes).unwrap());
            assert_eq!(came, sent);
        }
        (came, sent) => assert_eq!(came, Some(sent)),
    }
}

#[test]
fn every_message_crosses_a_pipe_unchanged() {
    for deflate in [false, true] {
        let (mut server, mut client) = Pipe::pair_deflating(deflate);
        for msg in client_messages() {
            client.send(&msg).unwrap();
            assert_eq!(server.try_recv(), Some(msg));
        }
        for msg in server_messages() {
            server.send(&msg).unwrap();
            came_as_sent(client.try_recv(), msg, deflate);
        }
        assert_eq!(client.try_recv(), None);
        assert!(!client.closed());
        drop(server);
        assert!(client.closed(), "the server's end went");
        assert!(client.send(&ClientMsg::Redraw).is_err());
    }
}

#[test]
fn messages_queue_in_order_and_a_bitmap_brings_its_bytes() {
    let (mut server, mut client) = Pipe::pair();
    let sent = server_messages();
    for msg in &sent {
        server.send(msg).unwrap();
    }
    let got: Vec<ServerMsg> = std::iter::from_fn(|| client.try_recv()).collect();
    assert_eq!(got, sent);
    let bytes = got.iter().find_map(|m| match m {
        ServerMsg::Bitmap(head) => Some(head.bytes.clone()),
        _ => None,
    });
    assert_eq!(bytes.as_deref(), Some(&vec![1, 2, 3, 4, 5, 6, 7, 8]));
}

#[test]
fn a_long_message_is_deflated_only_when_asked_and_reads_the_same() {
    let msg = ServerMsg::Said("all work and no play ".repeat(200));
    let mut plain = Vec::new();
    let mut deflated = Vec::new();
    cellix_wire::write(&mut plain, &msg, false).unwrap();
    cellix_wire::write(&mut deflated, &msg, true).unwrap();
    assert_eq!(plain[0], frame::MSG);
    assert_eq!(deflated[0], frame::DEFLATED);
    assert!(deflated.len() * 10 < plain.len(), "{}", deflated.len());
    for bytes in [plain, deflated] {
        let Incoming::Msg(payload) = cellix_wire::read(&mut &bytes[..]).unwrap() else {
            panic!("a message");
        };
        assert_eq!(cellix_wire::decode::<ServerMsg>(&payload).unwrap(), msg);
    }
    // A short one isn't worth it.
    let mut short = Vec::new();
    cellix_wire::write(&mut short, &ServerMsg::Said("hi".into()), true).unwrap();
    assert_eq!(short[0], frame::MSG);
}

#[test]
fn a_frame_of_an_unknown_kind_is_passed_over_and_an_oversized_one_refused() {
    let mut bytes = Vec::new();
    cellix_wire::write_frame(&mut bytes, b'?', b"something new").unwrap();
    cellix_wire::write(&mut bytes, &ClientMsg::Focus(false), false).unwrap();
    let read = cellix_wire::read(&mut &bytes[..]).unwrap();
    let Incoming::Msg(payload) = read else {
        panic!("a message");
    };
    assert_eq!(
        cellix_wire::decode::<ClientMsg>(&payload).unwrap(),
        ClientMsg::Focus(false)
    );
    let mut huge = vec![frame::MSG];
    huge.extend((cellix_wire::MAX_FRAME + 1).to_be_bytes());
    assert!(cellix_wire::read(&mut &huge[..]).is_err());
}

/// What a newer Cellix might send: a message, a shape and a reason this one doesn't have.
#[derive(Serialize)]
enum NewerServerMsg {
    Sparkle { level: u8, words: Vec<String> },
    Pointer(&'static str),
    Bye { reason: &'static str },
}

#[derive(Serialize)]
enum NewerClientMsg {
    Gesture { pinch: f32 },
    Command(NewerCommand),
}

#[derive(Serialize)]
enum NewerCommand {
    Teleport { to: String },
}

#[test]
fn an_unknown_message_from_a_newer_peer_reads_as_unknown_and_the_next_still_reads() {
    let (mut server, mut client) = Pipe::pair();
    let newer = [
        NewerServerMsg::Sparkle {
            level: 3,
            words: vec!["new".into()],
        },
        NewerServerMsg::Pointer("crosshair"),
        NewerServerMsg::Bye { reason: "Moved" },
    ];
    let mut bytes = Vec::new();
    for msg in &newer {
        cellix_wire::write(&mut bytes, msg, false).unwrap();
    }
    let mut got = Vec::new();
    let mut rest = &bytes[..];
    while let Ok(Incoming::Msg(payload)) = cellix_wire::read(&mut rest) {
        got.push(cellix_wire::decode::<ServerMsg>(&payload).unwrap());
    }
    assert_eq!(
        got,
        vec![
            ServerMsg::Unknown,
            ServerMsg::Pointer(Pointer::Unknown),
            ServerMsg::Bye {
                reason: ByeReason::Unknown
            },
        ]
    );
    let mut up = Vec::new();
    cellix_wire::write(&mut up, &NewerClientMsg::Gesture { pinch: 1.5 }, false).unwrap();
    let Incoming::Msg(payload) = cellix_wire::read(&mut &up[..]).unwrap() else {
        panic!("a message");
    };
    assert_eq!(
        cellix_wire::decode::<ClientMsg>(&payload).unwrap(),
        ClientMsg::Unknown
    );
    let mut up = Vec::new();
    let teleport = NewerClientMsg::Command(NewerCommand::Teleport { to: "moon".into() });
    cellix_wire::write(&mut up, &teleport, false).unwrap();
    let Incoming::Msg(payload) = cellix_wire::read(&mut &up[..]).unwrap() else {
        panic!("a message");
    };
    // A known message holding what isn't known: the connection takes it as unknown and
    // carries on with the next.
    assert!(cellix_wire::decode::<ClientMsg>(&payload).is_err());
    server.send(&ServerMsg::Said("after".into())).unwrap();
    assert_eq!(client.try_recv(), Some(ServerMsg::Said("after".into())));
}

#[test]
fn a_stream_carries_messages_both_ways_plain_and_armored() {
    for armor in [false, true] {
        let options = StreamOptions {
            deflate: true,
            armor,
        };
        let (down_read, down_write) = std::io::pipe().unwrap();
        let (up_read, up_write) = std::io::pipe().unwrap();
        let mut server: Stream<ServerMsg, ClientMsg> = Stream::new(up_read, down_write, options);
        let mut client: Stream<ClientMsg, ServerMsg> = Stream::new(down_read, up_write, options);
        for msg in client_messages() {
            client.send(&msg).unwrap();
            assert_eq!(server.recv_timeout(Duration::from_secs(10)), Some(msg));
        }
        for msg in server_messages() {
            server.send(&msg).unwrap();
            came_as_sent(client.recv_timeout(Duration::from_secs(10)), msg, true);
        }
        server.send(&ServerMsg::Said("x".repeat(5000))).unwrap();
        assert_eq!(
            client.recv_timeout(Duration::from_secs(10)),
            Some(ServerMsg::Said("x".repeat(5000)))
        );
        drop(server);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !client.closed() && std::time::Instant::now() < deadline {
            assert_eq!(client.recv_timeout(Duration::from_millis(50)), None);
        }
        assert!(client.closed(), "the server's end went");
    }
}

#[test]
fn armored_lines_pass_over_a_consoles_own_words() {
    let mut frame_bytes = Vec::new();
    cellix_wire::write(&mut frame_bytes, &ClientMsg::Focus(true), false).unwrap();
    let mut console = b"Last login: today\r\n$ cellix attach --stdio --armor .\r\n".to_vec();
    console.extend(armor::wrap(&frame_bytes));
    let line = armor::wrap(&frame_bytes);
    assert!(line.starts_with(armor::PREFIX.as_bytes()));
    assert!(!line.contains(&0x1b), "no control sequence");
    let mut reader = armor::Reader::new(&console[..]);
    let Incoming::Msg(payload) = cellix_wire::read(&mut reader).unwrap() else {
        panic!("a message");
    };
    assert_eq!(
        cellix_wire::decode::<ClientMsg>(&payload).unwrap(),
        ClientMsg::Focus(true)
    );
}

fn busy_grid() -> Grid {
    let mut grid = Grid::new(30, 6, Style::default());
    let style = Style {
        fg: Rgb(200, 10, 10),
        bg: Rgb(1, 2, 3),
        bold: true,
        italic: false,
        underline: true,
        painted: false,
    };
    grid.put_str(1, 1, "héllo 世界 👋", style, 30);
    grid.cursor = Some((3, 1));
    grid.caret = Some(Bounds::cells(3.5, 1.0, 0.1, 1.0));
    grid.bands = vec![10, 20];
    grid.edge = Some(Rgb(9, 9, 9));
    grid.roomy = true;
    grid.row_air = 150;
    grid.foot = 2;
    grid.row_bands = Some((5, vec![4, 8]));
    grid.cursor_shape = CursorShape::Block;
    grid.cursor_blinks = true;
    let from = grid.painted_so_far();
    grid.paint.push(Paint::Text {
        x: 64,
        y: 128,
        max_width: 640,
        text: "words".into(),
        color: Rgb(1, 1, 1),
        font: Font {
            mono: false,
            bold: true,
            italic: false,
            size: 90,
        },
        align_right: false,
        centred: true,
        underline: false,
        span_centred: true,
    });
    grid.paint.push(Paint::Image {
        bounds: Bounds::cells(1.0, 2.0, 4.0, 2.0),
        clip: Bounds::cells(0.0, 0.0, 30.0, 6.0),
        bitmap: Bitmap {
            id: 77,
            width: 2,
            height: 2,
            kind: Pixels::Coverage,
            pixels: Arc::new(vec![0, 64, 128, 255]),
        },
        color: Rgb(5, 5, 5),
    });
    grid.keep_to_rows(from, 1, 4);
    grid.spinner(20.0, 3, 0.86, Rgb(0, 200, 0), Style::default());
    grid.term_cursors.push(TermCursor {
        at: (4, 4),
        on: Cell {
            symbol: "x".into(),
            style,
        },
        off: Cell {
            symbol: "y".into(),
            style: Style::default(),
        },
        shape: CursorShape::Underline,
        blinks: true,
    });
    grid.blink_cell(
        4,
        4,
        Cell {
            symbol: "z".into(),
            style: Style::default(),
        },
    );
    grid.blink_to(false);
    grid
}

#[test]
fn a_grids_parts_make_the_same_grid_after_crossing_the_wire() {
    let grid = busy_grid();
    assert_eq!(Grid::from_parts(grid.to_parts()), grid);
    let bytes = cellix_wire::encode(&grid.to_parts()).unwrap();
    let parts: cellix_render::GridParts = cellix_wire::decode(&bytes).unwrap();
    let back = Grid::from_parts(parts);
    assert_eq!(back, grid, "every field, the private ones included");
    // A picture's pixels don't travel with it.
    let pixels = back.paint.iter().find_map(|p| match p {
        Paint::Image { bitmap, .. } => Some(bitmap.pixels.len()),
        _ => None,
    });
    assert_eq!(pixels, Some(0));
}

#[test]
fn parts_of_the_wrong_length_make_a_grid_of_its_size() {
    let mut parts = Grid::new(4, 3, Style::default()).to_parts();
    parts.cells.truncate(5);
    let grid = Grid::from_parts(parts);
    assert_eq!(grid.row_text(2), "    ");
    let mut parts = Grid::new(2, 2, Style::default()).to_parts();
    parts.cells.extend(parts.cells.clone());
    let grid = Grid::from_parts(parts);
    assert_eq!(grid.text(), "\n");
}

#[test]
fn a_stream_deflates_from_when_it_learns_the_link_is_remote() {
    use std::io::Read;
    let (mut raw, writer) = std::io::pipe().unwrap();
    let mut server: Stream<ServerMsg, ClientMsg> =
        Stream::new(std::io::empty(), writer, StreamOptions::default());
    let long = ServerMsg::Said("all work and no play ".repeat(200));
    let mut kind = |server: &mut Stream<ServerMsg, ClientMsg>| {
        server.send(&long).unwrap();
        let mut head = [0; 5];
        raw.read_exact(&mut head).unwrap();
        let mut payload =
            vec![0; u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize];
        raw.read_exact(&mut payload).unwrap();
        head[0]
    };
    assert_eq!(kind(&mut server), frame::MSG);
    // The Hello said the link is remote.
    server.set_deflate(true);
    assert_eq!(kind(&mut server), frame::DEFLATED);
    server.set_deflate(false);
    assert_eq!(kind(&mut server), frame::MSG);
}

#[test]
fn older_view_facts_leave_transfer_replies_off() {
    #[derive(Serialize)]
    struct EarlierView {
        overlay_open: bool,
    }

    let bytes = cellix_wire::encode(&EarlierView { overlay_open: true }).unwrap();
    let facts: ViewFacts = rmp_serde::from_slice(&bytes).unwrap();
    assert!(facts.overlay_open);
    assert!(!facts.transfer);
}

fn full_grid() -> ServerMsg {
    let (frame, _) = cellix_wire::grid::Sender::new()
        .frame(
            &busy_grid(),
            None,
            &mut cellix_wire::ledger::Sent::new(Link::Remote),
        )
        .unwrap();
    ServerMsg::Frame(frame)
}

#[test]
fn only_remote_grids_with_a_willing_client_share_history() {
    let grid = full_grid();
    let mut encoder = cellix_wire::Encoder::default();
    let mut decoder = cellix_wire::Decoder::default();
    let mut check = |encoder: &mut cellix_wire::Encoder, msg: &ServerMsg, remote, kind| {
        let mut bytes = vec![];
        encoder.write(&mut bytes, msg, remote).unwrap();
        assert_eq!(bytes[0], kind);
        let got = decoder.read(&mut &bytes[..]).unwrap();
        assert_eq!(got, Incoming::Msg(cellix_wire::encode(msg).unwrap()));
        bytes.len()
    };
    check(&mut encoder, &grid, true, frame::DEFLATED);
    encoder.enable_grid_history();
    check(&mut encoder, &grid, false, frame::MSG);
    let first = check(&mut encoder, &grid, true, frame::GRID);
    check(
        &mut encoder,
        &ServerMsg::Said("a".repeat(4096)),
        true,
        frame::DEFLATED,
    );
    let ServerMsg::Frame(mut large) = grid.clone() else {
        unreachable!()
    };
    large.paint.put.push(rmpv::Value::Binary(vec![0; 1 << 20]));
    check(
        &mut encoder,
        &ServerMsg::Frame(large),
        true,
        frame::DEFLATED,
    );
    assert!(check(&mut encoder, &grid, true, frame::GRID) < first / 2);
}

#[test]
fn grid_history_rejects_truncation_and_false_lengths() {
    let mut encoder = cellix_wire::Encoder::default();
    encoder.enable_grid_history();
    let mut bytes = vec![];
    encoder.write(&mut bytes, &full_grid(), true).unwrap();
    let mut chunk = bytes.split_off(5);
    let rejects = |payload: &[u8]| {
        let mut wire = vec![];
        cellix_wire::write_frame(&mut wire, frame::GRID, payload).unwrap();
        let err = cellix_wire::Decoder::default()
            .read(&mut &wire[..])
            .unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    };
    rejects(&chunk[..3]);
    rejects(&chunk[..chunk.len() - 1]);
    let size = u32::from_be_bytes(chunk[..4].try_into().unwrap());
    for length in [size - 1, size + 1, u32::MAX] {
        chunk[..4].copy_from_slice(&length.to_be_bytes());
        rejects(&chunk);
    }
}

#[test]
fn a_grid_stream_reads_each_update_without_waiting_for_the_next() {
    let ServerMsg::Frame(mut grid) = full_grid() else {
        unreachable!()
    };
    for armor in [false, true] {
        let options = StreamOptions {
            deflate: true,
            armor,
        };
        let (reader, writer) = std::io::pipe().unwrap();
        let mut server: Stream<ServerMsg, ClientMsg> =
            Stream::new(std::io::empty(), writer, options);
        let mut client: Stream<ClientMsg, ServerMsg> =
            Stream::new(reader, std::io::sink(), options);
        server.enable_grid_history();
        // Keep going past the 32 KiB dictionary. Every frame must be
        // readable in isolation from the following write.
        for seq in 1..=64 {
            grid.seq = seq;
            let msg = ServerMsg::Frame(grid.clone());
            server.send(&msg).unwrap();
            assert_eq!(client.recv_timeout(Duration::from_secs(5)), Some(msg));
        }
    }
}

/// Words that don't compress away, `size` bytes of them.
fn noise(size: usize) -> String {
    let mut x = size as u64 | 1;
    let letter = |_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        char::from(b"abcdefghijklmnopqrstuvwxyz ,.{}()"[(x % 33) as usize])
    };
    (0..size).map(letter).collect()
}

fn spliced(seq: u64, insert: String) -> ServerMsg {
    use cellix_wire::state::{Change, Delta};
    ServerMsg::Delta(Delta {
        epoch: 1,
        base: seq,
        seq: seq + 1,
        through: seq,
        changes: vec![Change::Splice {
            id: 17,
            from: seq,
            to: seq + 1,
            at: 0,
            remove: 0,
            lines: 1,
            insert,
            by: seq,
        }],
    })
}

/// A message that takes over 32 KiB compressed ended with the next one's chunk: the reader
/// refused it and hung up, so a remote workspace whose first data was that large closed the
/// moment it opened (0.42.0 and 0.42.1, over Vitrine and SSH). Each is whole by itself now.
#[test]
fn a_large_message_on_the_stream_is_whole_by_itself() {
    let mut encoder = cellix_wire::Encoder::default();
    let mut decoder = cellix_wire::Decoder::default();
    encoder.enable_grid_history();
    let mut large = 0;
    for (seq, size) in (1_000..1_000_000).step_by(20_011).enumerate() {
        let msg = spliced(seq as u64, noise(size));
        let mut bytes = vec![];
        encoder.write(&mut bytes, &msg, true).unwrap();
        assert_eq!(bytes[0], frame::GRID);
        assert!(bytes.ends_with(&[0, 0, 255, 255]), "cut short at {size}");
        large += usize::from(bytes.len() > 32 * 1024);
        let got = decoder.read(&mut &bytes[..]).unwrap();
        assert_eq!(got, Incoming::Msg(cellix_wire::encode(&msg).unwrap()));
    }
    assert!(large > 20, "{large}");
}

/// What an earlier Cellix cut short is still read, in order, so a new Desktop opens a workspace
/// whose server is one: at once where only the flush's mark is missing, and otherwise once the
/// next message brings its end. One never ended, or cut twice over, is refused.
#[test]
fn a_message_an_earlier_cellix_cut_short_is_read_with_the_next() {
    use flate2::{Compress, Compression, FlushCompress};
    let msgs: Vec<ServerMsg> = (0..4)
        .map(|seq| spliced(seq, noise([300, 120_000, 90, 40][seq as usize])))
        .collect();
    // How much of the large one's chunk waits for the next: its mark alone, or some of it.
    for kept_back in [1, 4, 5, 2_000] {
        let mut stream = Compress::new(Compression::default(), true);
        let mut left: Vec<u8> = Vec::new();
        let mut wire = Vec::new();
        for (i, msg) in msgs.iter().enumerate() {
            let bytes = cellix_wire::encode(msg).unwrap();
            let mut chunk = Vec::with_capacity(bytes.len() + 1024);
            stream
                .compress_vec(&bytes, &mut chunk, FlushCompress::Sync)
                .unwrap();
            let mut payload = (bytes.len() as u32).to_be_bytes().to_vec();
            payload.append(&mut left);
            payload.extend(&chunk);
            if i == 1 {
                left = payload.split_off(payload.len() - kept_back);
                assert!(payload.len() > 33 * 1024);
            }
            cellix_wire::write_frame(&mut wire, frame::GRID, &payload).unwrap();
        }
        let mut decoder = cellix_wire::Decoder::default();
        let mut from = &wire[..];
        for msg in &msgs {
            let got = decoder.read(&mut from).unwrap();
            assert_eq!(got, Incoming::Msg(cellix_wire::encode(msg).unwrap()));
        }
        assert!(decoder.read(&mut from).is_err(), "nothing more came");
    }
}

/// On a remote state link a state window's messages and the server's batches each continue
/// their direction's stream, and arrive as sent: a typed letter's action and its batch take
/// a few dozen bytes once the stream has seen a few.
#[test]
fn state_messages_share_the_stream_both_ways() {
    use cellix_wire::state::{Act, Action, Change, Delta};
    let options = StreamOptions {
        deflate: true,
        armor: false,
    };
    let (up_reader, up_writer) = std::io::pipe().unwrap();
    let (down_reader, down_writer) = std::io::pipe().unwrap();
    let mut server: Stream<ServerMsg, ClientMsg> = Stream::new(up_reader, down_writer, options);
    let mut client: Stream<ClientMsg, ServerMsg> = Stream::new(down_reader, up_writer, options);
    server.enable_grid_history();
    client.enable_grid_history();
    let (mut up, mut down) = (
        cellix_wire::Encoder::default(),
        cellix_wire::Encoder::default(),
    );
    up.enable_grid_history();
    down.enable_grid_history();
    let mut sizes = Vec::new();
    for serial in 1..=20u64 {
        let act = ClientMsg::Act(Act {
            epoch: 1,
            serial,
            target: 17,
            revision: serial,
            action: Action::Edit {
                at: serial,
                remove: 0,
                insert: "x".into(),
            },
        });
        let delta = ServerMsg::Delta(Delta {
            epoch: 1,
            base: serial,
            seq: serial + 1,
            through: serial,
            changes: vec![Change::Splice {
                id: 17,
                from: serial,
                to: serial + 1,
                at: serial,
                remove: 0,
                lines: 160_001,
                insert: "x".into(),
                by: serial,
            }],
        });
        client.send(&act).unwrap();
        assert_eq!(
            server.recv_timeout(Duration::from_secs(5)),
            Some(act.clone())
        );
        server.send(&delta).unwrap();
        assert_eq!(
            client.recv_timeout(Duration::from_secs(5)),
            Some(delta.clone())
        );
        let applied = ClientMsg::Applied { seq: serial + 1 };
        client.send(&applied).unwrap();
        assert_eq!(
            server.recv_timeout(Duration::from_secs(5)),
            Some(applied.clone())
        );
        // What the same three take on the wire, each direction its own stream.
        let mut size = 0;
        for msg in [&act, &applied] {
            let mut bytes = Vec::new();
            size += up.write(&mut bytes, msg, true).unwrap();
        }
        let mut bytes = Vec::new();
        size += down.write(&mut bytes, &delta, true).unwrap();
        sizes.push(size);
    }
    let late = &sizes[10..];
    assert!(late.iter().all(|n| *n <= 100), "bytes per letter {sizes:?}");
}

/// Only a label names a machine to other windows: never a path, an account, a socket or
/// several lines, and never longer than `MACHINE_MOST` (Codex on #108, 2).
#[test]
fn a_machine_label_is_one_short_line_never_a_path() {
    use cellix_wire::machine_label;
    for good in [
        "dev-box",
        "studio",
        "Huseyins-MacBook-Air",
        "this Mac",
        "東京",
        "box.local",
    ] {
        assert_eq!(machine_label(good).as_deref(), Some(good));
    }
    assert_eq!(machine_label("  dev-box \n").as_deref(), Some("dev-box"));
    for bad in [
        "",
        "   ",
        "/Users/alex/private/project",
        r"C:\Users\alex",
        "alex@studio",
        "studio\nAlso open in Desktop on elsewhere",
        "/tmp/cellix.sock",
        "host:22",
        &"a".repeat(cellix_wire::MACHINE_MOST + 1),
    ] {
        assert_eq!(machine_label(bad), None, "{bad:?}");
    }
}

/// The state route's fixed identities (the shell, the tree, Compass, Settings, and Review and
/// Comments, kept for 0.41) are each their own and stand below the first a document is given,
/// so no open file ever answers to one.
#[test]
fn the_fixed_object_ids_are_distinct_and_below_the_documents() {
    use cellix_wire::state::{FIRST_DOCUMENT, FIXED};
    let mut seen = std::collections::BTreeSet::new();
    for id in FIXED {
        assert!(id > 0 && id < FIRST_DOCUMENT, "{id} isn't a fixed one's");
        assert!(seen.insert(id), "{id} is given twice");
    }
    assert_eq!(
        (cellix_wire::state::REVIEW, cellix_wire::state::COMMENTS),
        (5, 6)
    );
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

/// A tab a newer peer has and this one doesn't, as 1.47's Machine to a peer before it, reads
/// as `Unknown`: the message still reads.
#[test]
fn a_tab_from_a_newer_peer_reads_as_unknown() {
    #[derive(Serialize)]
    enum Newer {
        Later,
    }
    let bytes = rmp_serde::to_vec_named(&Newer::Later).unwrap();
    let read: AboveTab = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(read, AboveTab::Unknown);
}

#[test]
fn a_summary_says_memory_is_short_to_old_and_new_peers_alike() {
    use cellix_wire::MemoryShort;
    // With no word of it, as from a server that has none: not short.
    let old = summary();
    let mut said = old.clone();
    said.memory_short = Some(MemoryShort { free: Some(7) });
    let read: Summary = rmp_serde::from_slice(&cellix_wire::encode(&old).unwrap()).unwrap();
    assert_eq!(read.memory_short, None);
    let read: Summary = rmp_serde::from_slice(&cellix_wire::encode(&said).unwrap()).unwrap();
    assert_eq!(read, said);
    // To a client that has no word of it: the rest is read as ever.
    #[derive(Deserialize)]
    struct Older {
        title: String,
    }
    let older: Older = rmp_serde::from_slice(&cellix_wire::encode(&said).unwrap()).unwrap();
    assert_eq!(older.title, said.title);
}

/// Once a write has failed nothing more is written, which would wait as long again and couldn't
/// be read; and a message whose bytes all went isn't said to have failed (#411).
#[test]
fn a_stream_that_failed_is_written_to_no_more() {
    use cellix_wire::Went;
    use std::io::{self, Write};
    use std::sync::Mutex;
    #[derive(Default)]
    struct Tries {
        writes: usize,
        writes_fail: bool,
        flush_fails: bool,
    }
    struct Failing(Arc<Mutex<Tries>>);
    impl Write for Failing {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let mut tries = self.0.lock().unwrap();
            tries.writes += 1;
            match tries.writes_fail {
                true => Err(io::ErrorKind::WouldBlock.into()),
                false => Ok(bytes.len()),
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            match self.0.lock().unwrap().flush_fails {
                true => Err(io::ErrorKind::BrokenPipe.into()),
                false => Ok(()),
            }
        }
    }
    let msg = ServerMsg::Clipboard("copied".into());
    for flush in [false, true] {
        let tries = Arc::new(Mutex::new(Tries::default()));
        let mut server: Stream<ServerMsg, ClientMsg> = Stream::new(
            std::io::empty(),
            Failing(tries.clone()),
            StreamOptions::default(),
        );
        server.send(&msg).unwrap();
        let first = server.receipt();
        assert_eq!(first.went(), Went::Written);
        tries.lock().unwrap().writes_fail = !flush;
        tries.lock().unwrap().flush_fails = flush;
        server.send(&msg).unwrap_err();
        let whole = if flush { Went::Written } else { Went::Failed };
        assert_eq!(server.receipt().went(), whole, "flush {flush}");
        let writes = tries.lock().unwrap().writes;
        server.send(&msg).unwrap_err();
        server.send_bytes(b"more").unwrap_err();
        assert_eq!(server.receipt().went(), Went::Failed);
        assert_eq!(tries.lock().unwrap().writes, writes, "written to no more");
        assert_eq!(first.went(), Went::Written, "what went stays so");
    }

    // One too large is never written. The next ones are, as a window whose paste was too large
    // still has its keys taken, but none is said to have gone with all before it.
    let tries = Arc::new(Mutex::new(Tries::default()));
    let options = StreamOptions::default();
    let stream: Stream<ServerMsg, ClientMsg> =
        Stream::new(std::io::empty(), Failing(tries.clone()), options);
    let (pipe, _other) = Pipe::pair();
    let large = vec![0; cellix_wire::MAX_FRAME as usize + 1];
    for mut conn in [Box::new(stream) as cellix_wire::ServerConn, pipe] {
        conn.send(&msg).unwrap();
        assert_eq!(conn.receipt().went(), Went::Written);
        conn.send_bytes(&large).unwrap_err();
        assert_eq!(conn.receipt().went(), Went::Failed);
        conn.send(&msg).unwrap();
        assert_eq!(conn.receipt().went(), Went::Failed);
    }
    assert_eq!(tries.lock().unwrap().writes, 2);
}
