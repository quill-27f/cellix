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
        // The machine it runs on, for the other windows' note (1.25, #108).
        display: Display {
            machine: Some("dev-box".into()),
            window: Some(7),
            ..Display::default()
        },
        caps: Caps {
            grid_history: true,
            regions: true,
            browser: true,
            acks_shown: true,
            list_answers: false,
            // Says when it's covered, and is until it says it isn't (1.44).
            covers: true,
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
        // An agent's question, its own kind since 1.21 (#127).
        inbox: vec![cellix_wire::InboxItem {
            kind: cellix_wire::InboxKind::Question,
            key: "ask:1".into(),
            title: "Claude Code asks: which table first?".into(),
            detail: "Claude Code".into(),
            ago_ms: 0,
            target: cellix_wire::InboxTarget::Session("Claude Code".into()),
            answerable: false,
            folder: "/home/me/api".into(),
            place: "api".into(),
            here: true,
            // Left out at 0, so these bytes are as before (1.34).
            occurrence: 0,
            words: Vec::new(),
            allow_once: false,
            reject_once: false,
        }],
        // Another window on the workspace (1.25, #108).
        others: vec![cellix_wire::Elsewhere {
            view: 2,
            kind: ClientKind::Desktop,
            machine: Some("studio".into()),
        }],
        // What Stop ends and its token, and why the last Stop was let go (1.34, #107).
        quit: cellix_wire::QuitState {
            has_jobs: true,
            ends: vec!["Claude Code".into()],
            stop: Some("5f0c2a1b9e7d4c3a".into()),
            refused: Some(
                "What Stop would end changed since it was shown: nothing was stopped".into(),
            ),
            ..cellix_wire::QuitState::default()
        },
        ..Summary::default()
    });
    cellix_wire::write(&mut out, &summary, false).unwrap();
    let view = ServerMsg::View(ViewFacts {
        transfer: true,
        ..ViewFacts::default()
    });
    cellix_wire::write(&mut out, &view, false).unwrap();
    use cellix_wire::browser::{
        Action, Task, Verb,
        computer::{Audit, Capture, Emulation, Input as Computer},
    };
    for (id, input) in [
        (
            1,
            Computer::Emulate {
                emulation: Emulation::Viewport {
                    width: 390,
                    height: 844,
                    dpr: 300,
                    mobile: true,
                    touch: true,
                },
            },
        ),
        (
            2,
            Computer::Capture {
                capture: Capture::Element {
                    selector: "main".into(),
                },
            },
        ),
        (
            3,
            Computer::Audit {
                audit: Audit::Layout,
            },
        ),
    ] {
        let task = ServerMsg::BrowserAction(Task {
            id,
            driver: "golden".into(),
            action: Action {
                tab: None,
                verb: Verb::Computer { input },
            },
        });
        cellix_wire::write(&mut out, &task, false).unwrap();
    }
    let mut sender = Sender::new();
    let mut sent = Sent::with_budget(1 << 20);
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
    let forwards = ClientMsg::Forwards(vec![cellix_wire::Forward {
        remote: 5173,
        local: 51001,
    }]);
    cellix_wire::write(&mut out, &forwards, false).unwrap();
    cellix_wire::write(&mut out, &ServerMsg::StopForward(5173), false).unwrap();
    // A restart keeping sessions, refused while what can't move runs, and asked again ending
    // it (1.29).
    for msg in restart_refused() {
        match msg {
            Either::Client(msg) => cellix_wire::write(&mut out, &msg, false).unwrap(),
            Either::Server(msg) => cellix_wire::write(&mut out, &msg, false).unwrap(),
        };
    }
    let mut grid = golden_grid();
    grid.tag_since(
        0,
        cellix_render::RegionKind::Dialog,
        Bounds::cells(2., 1., 10., 3.),
        123,
    );
    let (mut frame, heads) = sender.frame(&grid, None, &mut sent).unwrap();
    // The dialog placement it draws, which a window times (1.27).
    frame.dialog = Some(123);
    // The optional single channel on a remote picture (1.107).
    let grey = cellix_wire::BitmapHead {
        id: 8107,
        width: 2,
        height: 1,
        kind: Pixels::Rgba,
        encoding: cellix_wire::BitmapEncoding::Grey,
        deflated: false,
        bytes: Arc::default(),
    };
    cellix_wire::write(&mut out, &ServerMsg::Bitmap(grey), false).unwrap();
    cellix_wire::write_bytes(&mut out, &[17, 201]).unwrap();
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
    // How long that placement had stood as the window read its next input (1.27).
    let seen = ClientMsg::Seen {
        dialog: 123,
        ms: 320,
    };
    cellix_wire::write(&mut out, &seen, false).unwrap();
    // The window seen, then covered again (1.44).
    for covered in [false, true] {
        cellix_wire::write(&mut out, &ClientMsg::Covered(covered), false).unwrap();
    }
    for msg in golden_state()
        .into_iter()
        .chain(golden_tree())
        .chain(golden_program())
        .chain(golden_files())
        .chain(golden_colours())
        .chain(golden_compass())
        .chain(golden_open_from())
        .chain(golden_search())
        .chain(golden_suggest())
        .chain(golden_answer_seen())
        .chain(golden_settings())
        .chain(golden_bindings())
        .chain(golden_compass_open())
        .chain(golden_replace())
        .chain(golden_give())
        .chain(golden_problems())
        .chain(golden_review())
        .chain(golden_setup())
        .chain(golden_facts())
        .chain(golden_diagnostics())
        .chain(golden_quick())
        .chain(golden_starters())
        .chain(golden_project_tasks())
        .chain(golden_recent())
        .chain(golden_todos())
        .chain(golden_todo_dialog())
        .chain(golden_todo_links())
        .chain(golden_todo_give())
        .chain(golden_outline())
        .chain(golden_source())
        .chain(golden_brought())
        .chain(golden_margin())
        .chain(golden_vim())
        .chain(golden_ask())
        .chain(golden_preview())
        .chain(golden_notebook())
        .chain(golden_figures())
        .chain(golden_paper())
        .chain(golden_layouts())
        .chain(golden_badge())
        .chain(golden_marks())
    {
        match msg {
            Either::Client(msg) => cellix_wire::write(&mut out, &msg, false).unwrap(),
            Either::Server(msg) => cellix_wire::write(&mut out, &msg, false).unwrap(),
        };
    }
    out
}

enum Either {
    Client(ClientMsg),
    Server(ServerMsg),
}

/// A restart that keeps sessions, the server's answer that it stays and what would end, and
/// the restart asked again, ending them (1.29).
fn restart_refused() -> Vec<Either> {
    vec![
        Either::Client(ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        }),
        Either::Server(ServerMsg::Staying {
            ending: vec![
                "Claude Code's conversation in api".into(),
                "the shell in Terminal 2".into(),
            ],
        }),
        Either::Client(ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: true,
            expect: None,
        }),
    ]
}

/// A state window's conversation (1.13): its offer, the server's start and first snapshot,
/// a watch, a typed letter and the delta that confirms it, an answer, an ack and a resync.
fn golden_state() -> Vec<Either> {
    use cellix_wire::state::{
        Act, Action, Change, Chunk, Delta, Head, Lines, Object, Outcome, Reply, Resync, Shell,
        Snapshot, Start, Tab, Watch,
    };
    let offer = ClientMsg::Hello(Hello {
        major: cellix_wire::MAJOR,
        minor: cellix_wire::MINOR,
        version: "0.0.0".into(),
        client: ClientKind::Test,
        runtime: None,
        display: Display::default(),
        caps: Caps {
            regions: true,
            state: cellix_wire::state::VERSION,
            ..Caps::default()
        },
    });
    let shell = Shell {
        revision: 3,
        tabs: vec![Tab {
            id: 7,
            label: "main.rs".into(),
            path: "src/main.rs".into(),
            dirty: false,
            ..Tab::default()
        }],
        active: Some(7),
        ..Shell::default()
    };
    let head = Head {
        revision: 1,
        lines: 3,
        bytes: 24,
    };
    vec![
        Either::Client(offer),
        Either::Server(ServerMsg::StateStart(Start {
            version: cellix_wire::state::VERSION,
            epoch: 9,
            kinds: vec!["Shell".into(), "Document".into()],
            minor: cellix_wire::MINOR,
        })),
        Either::Server(ServerMsg::Snapshot(Snapshot {
            epoch: 9,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(shell.clone())),
                Object::Document {
                    id: 7,
                    head: head.clone(),
                    generation: 0,
                    chunks: Vec::new(),
                },
            ],
            through: 0,
        })),
        Either::Client(ClientMsg::Watch(Watch {
            id: 7,
            generation: 1,
            ranges: vec![Lines::new(0, 40)],
            need: vec![Lines::new(0, 40)],
            resolution: 0,
            revision: 0,
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 1,
            seq: 2,
            through: 0,
            changes: vec![Change::Chunk {
                id: 7,
                generation: 1,
                revision: 1,
                chunk: Chunk {
                    first: 0,
                    start: 0,
                    text: "fn main() {\n    世界\n}\n".into(),
                },
            }],
        })),
        Either::Client(ClientMsg::Applied { seq: 2 }),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 1,
            target: 7,
            revision: 1,
            action: Action::Edit {
                at: 3,
                remove: 0,
                insert: "x".into(),
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 2,
            seq: 3,
            through: 1,
            changes: vec![
                Change::Splice {
                    id: 7,
                    from: 1,
                    to: 2,
                    at: 3,
                    remove: 0,
                    lines: 4,
                    insert: "x".into(),
                    by: 1,
                },
                Change::Shell(Shell {
                    revision: 4,
                    tabs: vec![Tab {
                        dirty: true,
                        ..shell.tabs[0].clone()
                    }],
                    ..shell
                }),
            ],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 2,
            target: 7,
            revision: 2,
            action: Action::Save,
        })),
        Either::Server(ServerMsg::Reply(Reply {
            serial: 2,
            outcome: Outcome::Rejected,
            revision: 2,
            correction: Some("read only".into()),
            refused: None,
        })),
        Either::Client(ClientMsg::Resync(Resync {
            last_good: 3,
            ids: vec![7],
        })),
    ]
}

/// The tree and a question on the state route (1.16): a folder watched and sent whole, a
/// name that came, a question, its answer, its going, a command by id and a discard.
fn golden_tree() -> Vec<Either> {
    use cellix_wire::state::{
        Act, Action, Button, Change, Delta, Entry, Folder, Lines, Question, Shell, TREE, Tab, Watch,
    };
    let file = |name: &str, status| Entry {
        name: name.into(),
        dir: false,
        ignored: false,
        status,
        id: 0,
    };
    let question = Question {
        id: 40,
        title: "Save changes to main.rs?".into(),
        detail: "Your changes will be lost if you don't save them.".into(),
        buttons: vec![
            Button {
                label: "Save".into(),
                destructive: false,
                waits: false,
            },
            Button {
                label: "Discard".into(),
                destructive: true,
                waits: false,
            },
        ],
        default: None,
        cancel: None,
    };
    let act = |serial, target, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target,
            revision: 0,
            action,
        }))
    };
    vec![
        Either::Client(ClientMsg::Watch(Watch {
            id: TREE,
            generation: 1,
            ranges: vec![Lines::new(0, u32::MAX)],
            need: vec![Lines::new(0, u32::MAX)],
            resolution: 0,
            revision: 0,
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 3,
            seq: 4,
            through: 2,
            changes: vec![
                Change::Shell(Shell {
                    disabled_starters: Default::default(),
                    memory_tip: None,
                    page_numbers: false,
                    wide_pages: false,
                    steady_caret: false,
                    pane_left: false,
                    change_waits: false,
                    opens_comments: false,
                    newer: None,
                    changed_files: 0,
                    waits: None,
                    vim: false,
                    preview: None,
                    revision: 5,
                    tabs: vec![Tab {
                        id: 7,
                        label: "main.rs".into(),
                        path: "src/main.rs".into(),
                        dirty: true,
                        remote: true,
                        incomplete: true,
                        facts: None,
                        preview: None,
                    }],
                    active: None,
                    root: "golden".into(),
                    branch: Some("main".into()),
                    programs: Vec::new(),
                    keybindings: Default::default(),
                    problems: (0, 0),
                    plan: None,
                    ports: None,
                    problem_list: None,
                    agents: None,
                    consent: None,
                    start: None,
                    tracked: Vec::new(),
                    remote: None,
                    layouts: Default::default(),
                }),
                Change::Folder(Folder {
                    id: TREE,
                    path: String::new(),
                    revision: 1,
                    entries: vec![
                        Entry {
                            name: "src".into(),
                            dir: true,
                            ignored: false,
                            status: Some('M'),
                            id: 30,
                        },
                        file("Cargo.toml", None),
                    ],
                }),
            ],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 4,
            seq: 5,
            through: 2,
            changes: vec![
                Change::Entries {
                    id: TREE,
                    from: 1,
                    to: 2,
                    set: vec![file("README.md", Some('?'))],
                    removed: vec!["Cargo.toml".into()],
                },
                Change::Question(question),
            ],
        })),
        act(3, 40, Action::Answer(1)),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 5,
            seq: 6,
            through: 3,
            changes: vec![Change::Gone(40)],
        })),
        act(
            4,
            cellix_wire::state::SHELL,
            Action::Command("toggle_sidebar".into()),
        ),
        act(5, 7, Action::Discard),
    ]
}

fn golden_agents() -> cellix_wire::agents_list::Panel {
    use cellix_wire::agents_list::*;
    Panel {
        rows: vec![Row {
            icon: Icon::AgentClaude,
            name: "claude-1".into(),
            urgency: Urgency::NeedsYou,
            since: None,
            ago: Some("3m".into()),
            detail: "Claude asks to run make".into(),
            session: "s1".into(),
            parent: None,
            usage: Some(Usage {
                context: 10,
                window: 200,
                input: 30,
                output: 4,
                model: "m".into(),
            }),
            warn: false,
            title: "Pricing".into(),
            family: Family {
                leads: Some(2),
                folded: Some(true),
                question: Some(false),
                ..Default::default()
            },
        }],
        list: List {
            starters: vec![Starter {
                name: "Claude Code".into(),
                like: "claude".into(),
                runs: "claude".into(),
                shell: false,
            }],
            trees: vec![Tree {
                branch: "main".into(),
                folder: Some("w".into()),
                changes: 2,
            }],
            roles: vec![Role {
                name: "tester".into(),
                like: Some("claude".into()),
                installed: true,
                note: "tests".into(),
                place: "built in".into(),
            }],
            harness: Some(HarnessRow {
                title: "Single lead".into(),
                note: "Lead Claude".into(),
                paused: false,
            }),
            own_worktree: Some(true),
            none_found: None,
            shell_failed: false,
            docked: false,
        },
    }
}

/// A program on the state route (1.30): its tab in the shell, a watch of its screen and some
/// history, a snapshot of its head and lines, the changes that follow (head, lines, Find's
/// answer, pictures, a copy it asked for) and every kind of input a window sends it.
fn golden_program() -> Vec<Either> {
    use cellix_wire::state::program::{
        CellStyle, Colour, Cursor, Found, Head, Line, Placed, Row, Shape, Span, flags,
    };
    use cellix_wire::state::{
        Act, Action, Button, Change, Delta, Lines, Mark, Object, Outcome, ProgramTab, Question,
        Refused, Reply, Shell, Snapshot, Watch,
    };
    let port = cellix_wire::ports::PortRow {
        id: 5173,
        local: Some(51173),
        listener: Some(cellix_wire::ports::Listener {
            port: 5173,
            tab: "dev".into(),
            command: "serve".into(),
        }),
    };
    let plan = cellix_wire::state::Plan {
        request: 91,
        document: 45,
        revision: 3,
        author: "Codex".into(),
        comments: 2,
        preview: Some(("Steps 1 and 3".into(), cellix_wire::setup::Mode::Subagents)),
    };
    let head = Head {
        columns: 80,
        rows: 24,
        epoch: 2,
        base: 120,
        history: 120,
        alternate: false,
        cursor: Some(Cursor {
            column: 9,
            row: 23,
            shape: Shape::Bar,
            blinks: true,
        }),
        mouse: false,
        title: Some("cargo test".into()),
        bells: 1,
        exited: false,
        conversation: Some(Box::new(cellix_wire::state::program::Conversation {
            status: vec!["Enter to send".into()],
            entries: vec![cellix_wire::state::program::Entry::User("Hi".into())],
            controls: Some(cellix_wire::state::program::Controls {
                generation: 1,
                attached: vec!["notes.txt".into()],
                sign_in: Vec::new(),
            }),
            send_without: Some(13),
            edits: vec![cellix_wire::state::program::Edit {
                id: 8,
                entry: 0,
                path: "notes.txt".into(),
                preview: vec![('+', "new line".into())],
                decision: None,
            }],
            permission: Some(Box::new(cellix_wire::state::program::Permission {
                request: "2.0".into(),
                heading: "Agent asks to read a file".into(),
                claim: None,
                lines: vec!["file: notes.txt".into()],
                keyed: vec![0],
                marks: Vec::new(),
                required: 1,
                detail: "Read a file".into(),
                warning: None,
                choices: vec![cellix_wire::state::program::Choice::Allow],
            })),
            draft: "next".into(),
            anchor: 4,
            caret: 4,
            ..Default::default()
        })),
        stopped: Some(Box::new(cellix_wire::state::program::Stopped {
            title: "Stopped when you quit".into(),
            detail: "The conversation is saved.".into(),
            buttons: vec!["Resume".into(), "Close".into()],
            asks: true,
        })),
        asking: Some("Codex is asking: Which port?".into()),
    };
    let line = |at, text: &str| Line {
        at,
        row: Row {
            spans: vec![
                Span {
                    text: text.into(),
                    style: CellStyle {
                        fg: Colour::Indexed(2),
                        bg: Colour::Default,
                        flags: flags::BOLD | flags::UNDERCURL,
                        underline: Some(Colour::Rgb(255, 0, 0)),
                        link: Some("https://example.com".into()),
                    },
                    wide: false,
                    marks: vec![(0, "\u{301}".into())],
                },
                Span {
                    text: "界".into(),
                    style: CellStyle::default(),
                    wide: true,
                    marks: Vec::new(),
                },
            ],
        },
    };
    let act = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: 50,
            revision: 0,
            action,
        }))
    };
    vec![
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 6,
            seq: 7,
            through: 5,
            changes: vec![Change::Shell(Shell {
                revision: 6,
                programs: vec![
                    ProgramTab {
                        id: 50,
                        label: "claude".into(),
                        whole: "claude in cellix".into(),
                        serial: 3,
                        name: "claude".into(),
                        agent: Some("claude".into()),
                        shell: true,
                        task: false,
                        browser: false,
                        running: true,
                        exited: false,
                        context: Some(42),
                        mark: Some(Mark::NeedsYou),
                        acp: false,
                        helper: true,
                        session: Some("0b1c".into()),
                        was: Some(12),
                    },
                    ProgramTab {
                        id: 51,
                        label: "codex".into(),
                        mark: Some(Mark::Question),
                        ..ProgramTab::default()
                    },
                    ProgramTab {
                        id: 52,
                        label: "gemini".into(),
                        mark: Some(Mark::Failed),
                        ..ProgramTab::default()
                    },
                ],
                ..Shell::default()
            })],
        })),
        Either::Client(ClientMsg::Watch(Watch {
            id: 50,
            generation: 1,
            ranges: vec![Lines::new(100, 144)],
            need: vec![Lines::new(100, 144)],
            resolution: 0,
            revision: 0,
        })),
        Either::Server(ServerMsg::Snapshot(Snapshot {
            epoch: 9,
            seq: 8,
            objects: vec![Object::Program {
                id: 50,
                head: head.clone(),
                generation: 1,
                lines: vec![line(100, "older"), line(120, "top")],
            }],
            through: 5,
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 8,
            seq: 9,
            through: 5,
            changes: vec![
                Change::Program {
                    id: 50,
                    head: Head {
                        base: 121,
                        history: 121,
                        ..head
                    },
                },
                Change::Lines {
                    id: 50,
                    generation: 1,
                    lines: vec![line(144, "ok")],
                },
                Change::Found {
                    id: 50,
                    epoch: 2,
                    found: vec![Found {
                        line: 100,
                        column: 0,
                        columns: 5,
                    }],
                },
                Change::Pictures {
                    id: 50,
                    placed: vec![
                        Placed {
                            bitmap: 1 << 60,
                            line: 130,
                            column: 4,
                            columns: 10.0,
                            rows: 5.5,
                            offset: (0.25, 0.5),
                            layer: -1,
                            withheld: None,
                        },
                        Placed {
                            bitmap: 9,
                            line: 140,
                            column: 0,
                            columns: 40.0,
                            rows: 20.0,
                            offset: (0.0, 0.0),
                            layer: 0,
                            withheld: Some("too big to show here (300 MiB)".into()),
                        },
                    ],
                },
                Change::Copy {
                    id: 50,
                    text: "copied".into(),
                },
            ],
        })),
        act(
            6,
            Action::Key {
                key: Key::Up,
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
            },
        ),
        act(7, Action::Paste("pasted".into())),
        act(
            8,
            Action::Mouse {
                kind: cellix_wire::MouseKind::Left,
                column: 3,
                row: 4,
                fine: (3.5, 4.25),
                mods: Mods::default(),
            },
        ),
        act(
            9,
            Action::Resize {
                columns: 100,
                rows: 30,
            },
        ),
        act(10, Action::Focus(true)),
        act(11, Action::Find("error".into())),
        // A refusal that says which document and lines it's about (1.30).
        Either::Server(ServerMsg::Reply(Reply {
            serial: 0,
            outcome: Outcome::Rejected,
            revision: 4,
            correction: Some("Line 21 of long.txt is too long to show here (9 MiB)".into()),
            refused: Some(Refused {
                id: 7,
                generation: 3,
                lines: Lines::new(20, 21),
            }),
        })),
        // A question with the answers Enter and Esc give (1.30).
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 9,
            seq: 10,
            through: 0,
            changes: vec![Change::Question(Question {
                id: 41,
                title: "Allow this site to read the clipboard?".into(),
                detail: String::new(),
                buttons: vec![
                    Button {
                        label: "Allow".into(),
                        destructive: false,
                        waits: false,
                    },
                    Button {
                        label: "Don't allow".into(),
                        destructive: false,
                        waits: false,
                    },
                ],
                default: Some(1),
                cancel: Some(1),
            })],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 20,
            seq: 21,
            through: 18,
            changes: vec![Change::Launched { id: 42, serial: 18 }],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 21,
            seq: 22,
            through: 18,
            changes: vec![Change::Shell(Shell {
                plan: Some(Box::new(plan.clone())),
                ..Default::default()
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 19,
            target: plan.document,
            revision: plan.revision,
            action: Action::Plan {
                seen: Box::new(plan.clone()),
                decision: cellix_wire::state::PlanDecision::Approve(Some(
                    cellix_wire::setup::Mode::Team,
                )),
                ms: 425,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 20,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::WatchPorts(true),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 21,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::WatchAgents(true),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 22,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Agents {
                press: cellix_wire::agents_list::Press::Role(1, "tester".into()),
                menu: true,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 23,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::PickMenu {
                serial: 22,
                path: vec![1, 0],
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 28,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Problems(cellix_wire::problems::Press::Ask {
                file: "src/lib.rs".into(),
                item: cellix_wire::problems::Item {
                    error: true,
                    line: 2,
                    message: "expected `;`".into(),
                },
                draft: 3,
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Branches(cellix_wire::branches::Press::New("topic".into())),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: 3,
            revision: 3,
            action: Action::Timeline(cellix_wire::timeline::Press::Open("abc123".into())),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: 3,
            revision: 3,
            action: Action::MoveTab(Some(2)),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: 3,
            revision: 3,
            action: Action::CommentOutput {
                output: cellix_wire::ask::Output {
                    text: "error: no such file".into(),
                    line: 41,
                    epoch: 2,
                },
                text: "Why?".into(),
                kind: "Question".into(),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: 3,
            revision: 3,
            action: Action::Ask(cellix_wire::ask::Ask::Output {
                output: cellix_wire::ask::Output {
                    text: "error: no such file".into(),
                    line: 41,
                    epoch: 2,
                },
                question: "Why?".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: 3,
            revision: 3,
            action: Action::Offer(cellix_wire::offer::Answer {
                title: "Install Java support?".into(),
                button: "Not Now".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 32,
            target: 3,
            revision: 3,
            action: Action::Map(40),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 31,
            target: 9,
            revision: 3,
            action: Action::Synctex(cellix_wire::synctex::Press::At {
                page: 1,
                x: 72.0,
                y: 90.25,
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 30,
            target: 7,
            revision: 3,
            action: Action::Turns(cellix_wire::turns::Press::Find("refund".into())),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 29,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Context(cellix_wire::context::Press::Open {
                serial: 2,
                row: cellix_wire::context::Row::File(0),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 28,
            target: cellix_wire::state::TREE,
            revision: 0,
            action: Action::Explorer(cellix_wire::explorer::Press::New {
                dir: "src".into(),
                name: "refund.rs".into(),
                folder: false,
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 31,
            revision: 0,
            action: Action::Name(cellix_wire::names::Press::Tab("Refunds".into())),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 4,
            revision: 2,
            action: Action::Git(cellix_wire::git::Press::Stashes(
                cellix_wire::git::StashPick::Drop,
            )),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 4,
            revision: 2,
            action: Action::Git(cellix_wire::git::Press::Compare {
                copied: Some("one".into()),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 4,
            revision: 2,
            action: Action::Git(cellix_wire::git::Press::Conflict {
                line: 3,
                how: cellix_wire::git::Conflict::Next,
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 4,
            revision: 2,
            action: Action::Git(cellix_wire::git::Press::Pick { list: 26, index: 1 }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 28,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Task(Box::new(cellix_wire::task::Press::Do {
                task: "s1@5".into(),
                step: cellix_wire::task::At { plan: false, at: 5 },
                what: cellix_wire::task::Do::File("src/lib.rs".into()),
            })),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 26,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Folders(cellix_wire::folders::Press::Search {
                fresh: true,
                text: "~/dev/".into(),
                starts: Default::default(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 25,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::StartPage(cellix_wire::start_page::Press::NewDocument(
                "notes.md".into(),
            )),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 24,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Consent {
                card: "4".into(),
                choice: cellix_wire::consent::Choice::Allow,
                ms: 900,
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 22,
            seq: 23,
            through: 22,
            changes: vec![Change::Menu(cellix_wire::agents_list::Menu {
                serial: 22,
                rows: vec![cellix_wire::agents_list::MenuRow {
                    label: "Start".into(),
                    on: true,
                    ..Default::default()
                }],
            })],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 22,
            seq: 23,
            through: 22,
            changes: vec![Change::Shell(Shell {
                agents: Some(Box::new(golden_agents())),
                consent: Some(Box::new(cellix_wire::consent::Consent {
                    card: "4".into(),
                    title: "Claude Code wants to start Codex".into(),
                    tab: Some("Review the queue".into()),
                    like: "claude".into(),
                    quoted: "as reviewer: \"read queue.rs\"".into(),
                    note: "It runs as you do, in this folder.".into(),
                })),
                start: Some(Box::new(cellix_wire::start_page::Page {
                    running: None,
                    vscode: true,
                    agents: vec![("Claude Code".into(), "claude".into())],
                    commented: true,
                    harness: false,
                    tracked: false,
                    recent: vec![cellix_wire::start_page::Recent {
                        name: "queue".into(),
                        within: "~/dev".into(),
                    }],
                })),
                ..Default::default()
            })],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 22,
            seq: 23,
            through: 20,
            changes: vec![Change::Shell(Shell {
                ports: Some(Box::new([port.clone()])),
                problem_list: Some(Box::new(cellix_wire::problems::List {
                    files: vec![cellix_wire::problems::File {
                        name: "src/lib.rs".into(),
                        items: vec![cellix_wire::problems::Item {
                            error: true,
                            line: 2,
                            message: "expected `;`".into(),
                        }],
                    }],
                    more: 1,
                })),
                ..Default::default()
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 21,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Port {
                row: port,
                action: cellix_wire::ports::PortAction::Stop,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 22,
            target: plan.document,
            revision: plan.revision,
            action: Action::Plan {
                seen: Box::new(plan.clone()),
                decision: cellix_wire::state::PlanDecision::Machines,
                ms: 460,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 61,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::ReviewWith(cellix_wire::state::ReviewWith::List),
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 61,
            seq: 62,
            through: 61,
            changes: vec![Change::Reviewers(cellix_wire::state::Reviewers {
                serial: 61,
                agents: vec![("Quick review".into(), "codex".into())],
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 62,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::ReviewWith(cellix_wire::state::ReviewWith::Pick {
                serial: 61,
                index: 0,
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 63,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::ReviewWith(cellix_wire::state::ReviewWith::Settings { serial: 61 }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 64,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Worktree(cellix_wire::state::WorktreePress::New),
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 62,
            seq: 63,
            through: 64,
            changes: vec![Change::Worktree(cellix_wire::state::WorktreeInfo {
                serial: 64,
                from: ("main".into(), "0123456".into()),
                prefix: "queue.worktrees/".into(),
                agents: vec!["Codex".into()],
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 65,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Worktree(cellix_wire::state::WorktreePress::Create {
                serial: 64,
                branch: "fix/pop".into(),
                agent: Some(0),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 66,
            target: 1,
            revision: 8,
            action: Action::Typed {
                at: 4,
                remove: 0,
                insert: "é".into(),
                after: Some(65),
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 23,
            seq: 24,
            through: 22,
            changes: vec![Change::PlanMachines {
                serial: 22,
                machines: vec![("builder".into(), "dev@build".into())],
            }],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 23,
            target: plan.document,
            revision: plan.revision,
            action: Action::Plan {
                seen: Box::new(plan),
                decision: cellix_wire::state::PlanDecision::On {
                    serial: 22,
                    index: 0,
                },
                ms: 620,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 24,
            target: 42,
            revision: 7,
            action: Action::StepProblem {
                line: 3,
                forward: false,
                extra: -1,
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 24,
            seq: 25,
            through: 24,
            changes: vec![Change::Problem {
                serial: 24,
                found: Some((8, "Missing comma".into())),
            }],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 25,
            target: 42,
            revision: 7,
            action: Action::Definition { at: 12 },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 25,
            seq: 26,
            through: 25,
            changes: vec![Change::Definition {
                serial: 25,
                result: Ok(cellix_wire::state::Definition {
                    path: "src/lib.rs".into(),
                    line: 8,
                    column: 11,
                    utf16: true,
                }),
            }],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 26,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::SearchProject {
                query: cellix_wire::state::ProjectQuery {
                    text: "two".into(),
                    case: true,
                    whole: false,
                    regex: false,
                },
                replace: Some("two".into()),
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 26,
            seq: 27,
            through: 26,
            changes: vec![Change::ProjectResults(cellix_wire::state::ProjectResults {
                serial: 26,
                limited: false,
                hits: vec![cellix_wire::state::ProjectMatch {
                    path: "src/lib.rs".into(),
                    line: 42,
                    column: 4,
                    len: 3,
                    text: "one two".into(),
                }],
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 27,
            target: 42,
            revision: 7,
            action: Action::Carets {
                from: cellix_wire::state::CaretsFrom::Selection { anchor: 2, head: 5 },
                step: cellix_wire::state::CaretStep::Next,
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 27,
            seq: 28,
            through: 27,
            changes: vec![Change::Carets(cellix_wire::state::Carets {
                id: 42,
                serial: 27,
                revision: 7,
                primary: 1,
                spans: vec![
                    cellix_wire::state::Match {
                        from: (0, 2),
                        to: (0, 5),
                    },
                    cellix_wire::state::Match {
                        from: (1, 0),
                        to: (1, 3),
                    },
                ],
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 28,
            target: 42,
            revision: 7,
            action: Action::Carets {
                from: cellix_wire::state::CaretsFrom::Selection { anchor: 2, head: 5 },
                step: cellix_wire::state::CaretStep::Track(true),
            },
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 28,
            seq: 29,
            through: 28,
            changes: vec![Change::Shell(cellix_wire::state::Shell {
                revision: 21,
                tracked: vec![(42, 3)],
                ..Default::default()
            })],
        })),
        Either::Server(ServerMsg::Snapshot(Snapshot {
            epoch: 9,
            seq: 30,
            through: 28,
            objects: vec![Object::Comments(Box::new(cellix_wire::comments::Shown {
                revision: 1,
                checks: cellix_wire::comments::Checks {
                    suggestions: vec![(17, 2)],
                    detached: Some(5),
                    warning: Some(cellix_wire::comments::Warning {
                        reason: cellix_wire::comments::Unsaved::Changed,
                        kept: Some(3),
                        detail: "Kept in .cellix/threads.mine-3.json".into(),
                    }),
                    ..Default::default()
                },
                threads: vec![cellix_wire::comments::Card {
                    uncertain: None,
                    post_from: Some(1),
                    revision: 2,
                    thread: cellix_wire::review::threads::Thread {
                        id: 8,
                        file: "report.md".into(),
                        line: 2,
                        text: "Check the date".into(),
                        ..Default::default()
                    },
                }],
                ..Default::default()
            }))],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 30,
            seq: 31,
            through: 28,
            changes: vec![Change::Comments(Box::new(cellix_wire::comments::Changed {
                pictures: Some(vec![cellix_wire::comments::Thumbnail {
                    name: "chart.png".into(),
                    bitmap: 74,
                    width: 1024,
                    height: 384,
                }]),
                from: 1,
                to: 2,
                moved: vec![cellix_wire::comments::Moved {
                    id: 8,
                    anchor: cellix_wire::comments::Anchor {
                        line: 3,
                        ..Default::default()
                    },
                }],
                ..Default::default()
            }))],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 29,
            target: cellix_wire::state::COMMENTS,
            revision: 1,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::Resolve(true),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 30,
            target: cellix_wire::state::COMMENTS,
            revision: 1,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::Write {
                    mode: cellix_wire::comments::Write::Reply,
                    kind: None,
                    text: "March 8".into(),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 31,
            target: cellix_wire::state::COMMENTS,
            revision: 1,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::AskDelete(Some(0)),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 32,
            target: cellix_wire::state::COMMENTS,
            revision: 2,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Undo(92),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 33,
            target: cellix_wire::state::COMMENTS,
            revision: 3,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::Deliver {
                    to: cellix_wire::comments::Destination::Program {
                        id: 45,
                        serial: 4,
                        name: "Agent".into(),
                    },
                    what: cellix_wire::comments::SendWhat::One,
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 34,
            target: cellix_wire::state::COMMENTS,
            revision: 3,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::Check {
                    reply: Some(0),
                    step: cellix_wire::comments::CheckStep::Run(
                        cellix_wire::comments::CheckKind::Validate,
                    ),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 35,
            target: cellix_wire::state::COMMENTS,
            revision: 3,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::CheckAll {
                    kind: cellix_wire::comments::CheckKind::Polish,
                    ids: vec![8, 5],
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 36,
            target: cellix_wire::state::COMMENTS,
            revision: 3,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::StopChecks(724),
            },
        })),
        Either::Client(ClientMsg::AttachPictures {
            number: 8,
            paste: cellix_wire::Paste::Files(vec![cellix_wire::FileItem {
                name: "chart one.png".into(),
                bytes: vec![0, 12, 255],
            }]),
        }),
        Either::Client(ClientMsg::StorePagePicture {
            number: 9,
            document: 4,
            picture: cellix_wire::Picture {
                mime: "image/png".into(),
                bytes: vec![0, 12, 255],
            },
        }),
        Either::Server(ServerMsg::StoredPaste {
            number: 8,
            paths: vec![".cellix/pasted/chart-one.png".into()],
            warning: None,
        }),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 37,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Pictures(vec!["chart.png".into()]),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 38,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Inspect("chart.png".into()),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 39,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::BrowsePictures(39),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 40,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::ResolveAddressed(vec![1, 3]),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 41,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 2,
                press: cellix_wire::comments::Press::Suggestion { keep: true },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 42,
            target: 17,
            revision: 8,
            action: Action::Rewrite {
                thread: 2,
                card: 3,
                accept: false,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 43,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 2,
                press: cellix_wire::comments::Press::DeclineRewrite,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 44,
            target: cellix_wire::state::COMMENTS,
            revision: 4,
            action: Action::Comment {
                thread: 2,
                press: cellix_wire::comments::Press::MakeTodo {
                    title: "Correct the date".into(),
                    description: "> Next Friday".into(),
                    priority: cellix_wire::review::todos::Priority::High,
                    owner: Some((8, "Codex".into())),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 47,
            target: cellix_wire::state::COMMENTS,
            revision: 12,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::ChooseComments,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 55,
            target: cellix_wire::state::COMMENTS,
            revision: 12,
            action: Action::Comment {
                thread: 8,
                press: cellix_wire::comments::Press::BeginDraft(5),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 56,
            target: cellix_wire::state::COMMENTS,
            revision: 12,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::CancelDraft(5),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 57,
            target: cellix_wire::state::COMMENTS,
            revision: 12,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::SaveDetached {
                    draft: 5,
                    text: "Still here".into(),
                    kind: String::new(),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 48,
            target: cellix_wire::state::COMMENTS,
            revision: 13,
            action: Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::AskReview {
                    document: cellix_wire::remote::Doc {
                        id: 22,
                        version: "3".into(),
                        synced: 17,
                        server: "team-docs".into(),
                        others: 2,
                    },
                    action: cellix_wire::comments::ReviewAction::PostAll(vec![3, 4]),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 47,
            target: cellix_wire::state::COMMENTS,
            revision: 12,
            action: Action::Comment {
                thread: 3,
                press: cellix_wire::comments::Press::Post {
                    document: cellix_wire::remote::Doc {
                        id: 22,
                        version: "3".into(),
                        synced: 17,
                        server: "team-docs".into(),
                        others: 2,
                    },
                    reply: Some(1),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 46,
            target: cellix_wire::state::SHELL,
            revision: 7,
            action: Action::Remote(cellix_wire::remote::Press::Through {
                request: 44,
                server: "team-docs".into(),
            }),
        })),
        Either::Server(ServerMsg::Delta(cellix_wire::state::Delta {
            epoch: 9,
            base: 6,
            seq: 7,
            through: 46,
            changes: vec![cellix_wire::state::Change::Shell(
                cellix_wire::state::Shell {
                    remote: Some(Box::new(cellix_wire::remote::Docs {
                        tabs: vec![cellix_wire::remote::Doc {
                            id: 22,
                            version: "3".into(),
                            synced: 17,
                            server: "team-docs".into(),
                            others: 2,
                        }],
                        read: Some(cellix_wire::remote::Read {
                            serial: 46,
                            stage: cellix_wire::remote::Stage::Done {
                                open: Some(".cellix/remote/report/doc.md".into()),
                                notice: "Read the report".into(),
                            },
                        }),
                    })),
                    ..Default::default()
                },
            )],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 45,
            target: 22,
            revision: 7,
            action: Action::AddComment(cellix_wire::comments::NewComment {
                file: "report.md".into(),
                from: 6,
                to: 11,
                quote: "canal".into(),
                text: "Which one?".into(),
                kind: String::new(),
            }),
        })),
        Either::Server(ServerMsg::Delta(cellix_wire::state::Delta {
            epoch: 9,
            base: 3,
            seq: 4,
            through: 39,
            changes: vec![cellix_wire::state::Change::PictureFiles(
                cellix_wire::comments::PictureFiles {
                    serial: 39,
                    files: vec!["images/plot one.png".into()],
                    limited: false,
                },
            )],
        })),
    ]
}

/// The colours of a document's code (1.31): each line's runs, by byte within the line, at a
/// revision, one line with none.
fn golden_colours() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, Run, Token};
    let run = |start, end, token| Run { start, end, token };
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 9,
        base: 10,
        seq: 11,
        through: 0,
        changes: vec![Change::Colours {
            id: 7,
            revision: 5,
            lines: vec![
                (
                    0,
                    vec![run(0, 2, Token::Keyword), run(3, 7, Token::Function)],
                ),
                (1, vec![run(4, 10, Token::Comment)]),
                (2, Vec::new()),
            ],
        }],
    }))]
}

/// Compass on the state route (1.32): a snapshot that holds it, a batch that changes it, and
/// the window's presses on it.
fn golden_compass() -> Vec<Either> {
    use cellix_wire::compass::{
        BriefAct, BriefPress, CatchUps, Drift, Kind, Need, NeedKind, Press, Preview, Project,
        Running, Shown, Since, Source, SourceKind, Status, TodoCount, Tracked, Waiting,
    };
    use cellix_wire::state::{Act, Action, COMPASS, Change, Delta, Object, Snapshot};
    let root = PathBuf::from("/work/sync");
    let project = Project {
        root: root.clone(),
        name: "sync".into(),
        kind: Kind::Product,
        status: Status::Quiet { days: 3 },
        where_it_stands: "Released 0.2.0: sync works offline.".into(),
        stands_read: true,
        needs_you: vec![Need {
            kind: NeedKind::Confirm,
            title: "claude noted, for your yes: sync over SSH.".into(),
            id: "9cf10d60160".into(),
            at: 1_797_701_509_752,
            source: Source::new(SourceKind::Note, "9cf10d60160"),
        }],
        events: Vec::new(),
        releases: Vec::new(),
        decisions: Vec::new(),
        last_commit: Some(1_795_953_600_000),
        activity_by_day: Vec::new(),
        side_paths: Vec::new(),
        todos: TodoCount { open: 2, urgent: 1 },
        brief_states: Default::default(),
        brief_synthesis: None,
        asked: Vec::new(),
        flags: Vec::new(),
        research: None,
        harness: None,
        engineering: Default::default(),
        catch_ups: CatchUps::default(),
        commit_times: vec![1_795_953_600_000, 1_793_491_200_000],
    };
    let tracked = Tracked::new(root.clone(), Kind::Product);
    let shown = Shown {
        projects: vec![project],
        tracked: vec![tracked.clone()],
        folders: vec![(root.clone(), Some(tracked))],
        fresh: true,
        last_read: Some(1_797_701_510_000),
        summary_agent: Some("Claude".into()),
        summaries_a_day: 2,
        drifts: vec![(
            (root.clone(), Since::Start),
            Some(Drift {
                file: "docs/PLAN.md".into(),
                then: 1_793_491_200_000,
                kept: vec!["Sync".into()],
                added: vec!["Offline".into()],
                gone: Vec::new(),
                events: Vec::new(),
                summary: "1 kept, 1 added.".into(),
            }),
        )],
        running: Some(Running {
            root: root.clone(),
            id: "c1".into(),
            agent: "Claude".into(),
            asking: false,
            waiting: Waiting::Told,
            task_arg: false,
        }),
        preview: Some(Preview {
            folder: root.clone(),
            loading: true,
            ..Preview::default()
        }),
        seen: vec![(root.clone(), 1_797_701_000_000)],
        ..Shown::default()
    };
    let mut changed = shown.clone();
    changed.projects[0].needs_you.clear();
    changed.running = None;
    let act = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 11,
            serial,
            target: COMPASS,
            revision: 0,
            action,
        }))
    };
    vec![
        Either::Server(ServerMsg::Snapshot(Snapshot {
            epoch: 11,
            seq: 1,
            objects: vec![Object::Compass(Box::new(shown))],
            through: 0,
        })),
        act(1, Action::Compass(Press::Track { research: true })),
        act(
            2,
            Action::Compass(Press::Answer {
                root: root.clone(),
                id: "9cf10d60160".into(),
                yes: true,
            }),
        ),
        act(
            3,
            Action::Compass(Press::Drift(root.clone(), Since::Time(42))),
        ),
        act(4, Action::Compass(Press::Looked(vec![root.clone()]))),
        act(5, Action::Compass(Press::CatchUpStop)),
        act(
            6,
            Action::Compass(Press::Brief {
                root: root.clone(),
                preview: false,
                press: BriefPress::Act("specify-criteria".into(), BriefAct::Defer),
            }),
        ),
        act(
            7,
            Action::Compass(Press::Brief {
                root: root.clone(),
                preview: true,
                press: BriefPress::Evidence("harness.json:3".into()),
            }),
        ),
        act(8, Action::Compass(Press::Ask("Why SQLite?".into()))),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 11,
            base: 1,
            seq: 2,
            through: 8,
            changes: vec![Change::Compass(Box::new(changed))],
        })),
    ]
}

/// Give's menu (1.40): who the server offers a recommendation to, as Compass is sent, and a
/// recommendation given to a new agent and to a tab from its menu. And a research project's
/// figures asked for, and one as the window is sent it.
fn golden_give() -> Vec<Either> {
    use cellix_render::Icon;
    use cellix_wire::compass::{BriefPress, GiveTo, Giver, Givers, Pictured, Press, Shown};
    use cellix_wire::state::{Act, Action, COMPASS, Change, Delta};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: COMPASS,
            revision: 0,
            action: Action::Compass(Press::Brief {
                root: "/work/atlas".into(),
                preview: false,
                press,
            }),
        }))
    };
    let giver = |label: &str, icon, note: Option<&str>, to| Giver {
        label: label.into(),
        icon,
        note: note.map(str::to_string),
        to,
    };
    let shown = Shown {
        give: Some(Givers {
            default: Some(giver(
                "Give to Claude",
                Some(Icon::AgentClaude),
                None,
                GiveTo::New("claude".into()),
            )),
            groups: vec![
                (
                    "Open tabs".into(),
                    vec![giver(
                        "Claude 2",
                        Some(Icon::AgentClaude),
                        Some("free"),
                        GiveTo::Tab(7),
                    )],
                ),
                (
                    "Harness".into(),
                    vec![
                        giver(
                            "The lead",
                            Some(Icon::Harness),
                            Some("picks the role"),
                            GiveTo::Lead,
                        ),
                        giver(
                            "Reviewer",
                            Some(Icon::AgentCodex),
                            Some("not open"),
                            GiveTo::Role("reviewer".into()),
                        ),
                    ],
                ),
            ],
        }),
        // A research paper's figure, decoded for this window (1.43).
        pictures: vec![Pictured {
            path: "/work/atlas/paper/loss.png".into(),
            bitmap: 0x5eed,
            width: 40.5,
            height: 12.0,
        }],
        ..Shown::default()
    };
    vec![
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 0,
            target: COMPASS,
            revision: 0,
            action: Action::Compass(Press::Pictures("/work/atlas".into())),
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 14,
            seq: 15,
            through: 0,
            changes: vec![Change::Compass(Box::new(shown))],
        })),
        act(
            1,
            BriefPress::GiveTo("sync-ssh".into(), GiveTo::New("codex".into())),
        ),
        act(2, BriefPress::GiveTo("sync-ssh".into(), GiveTo::Tab(7))),
    ]
}

/// Compass's Open (1.38): a project's file at a line, and a Brief's evidence, and the
/// document the server opened, to this window.
fn golden_compass_open() -> Vec<Either> {
    use cellix_wire::compass::Press;
    use cellix_wire::state::{Act, Action, COMPASS, Change, Delta};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: COMPASS,
            revision: 0,
            action: Action::Compass(press),
        }))
    };
    vec![
        act(
            1,
            Press::Open {
                root: "/work/atlas".into(),
                file: "docs/PLAN.md".into(),
                line: Some(4),
                evidence: false,
            },
        ),
        act(
            2,
            Press::Open {
                root: "/work/atlas".into(),
                file: "src/sync.rs:18".into(),
                line: None,
                evidence: true,
            },
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 13,
            seq: 14,
            through: 1,
            changes: vec![Change::Opened {
                id: 8,
                line: Some(4),
            }],
        })),
    ]
}

/// A Ctrl+press on what a program's output names (1.33): a file at a line and a web address,
/// and the document the server opened for the first, to this window.
fn golden_open_from() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta};
    let act = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: 50,
            revision: 0,
            action,
        }))
    };
    vec![
        act(
            1,
            Action::OpenFrom {
                name: "src/main.rs".into(),
                line: Some(12),
            },
        ),
        act(
            2,
            Action::OpenFrom {
                name: "https://example.com/docs".into(),
                line: None,
            },
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 12,
            seq: 13,
            through: 2,
            changes: vec![Change::Opened {
                id: 7,
                line: Some(12),
            }],
        })),
    ]
}

/// Find in a document (1.33): a search with its switches, where it found the words, what a
/// regular expression that doesn't parse finds, and the empty query that stops it.
fn golden_suggest() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, Suggestion, SuggestionKind};
    let act = |serial, at, forced| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: 7,
            revision: 4,
            action: Action::Suggest { at, forced },
        }))
    };
    let delta = |seq, through, change| {
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: seq - 1,
            seq,
            through,
            changes: vec![change],
        }))
    };
    let item = |label: &str, kind| Suggestion {
        label: label.into(),
        kind,
    };
    vec![
        act(6, 21, false),
        delta(
            16,
            6,
            Change::Suggestions {
                id: 7,
                typed: 3,
                items: vec![
                    item("counter", SuggestionKind::Word),
                    item("const", SuggestionKind::Keyword),
                    item("count_of", SuggestionKind::Symbol),
                    item("sec:intro", SuggestionKind::Key),
                ],
                more: false,
            },
        ),
        act(7, 22, true),
        delta(
            17,
            7,
            Change::Suggestions {
                id: 7,
                typed: 0,
                items: Vec::new(),
                more: false,
            },
        ),
        // None yet, and a language server still to answer (1.39).
        act(8, 23, false),
        delta(
            18,
            8,
            Change::Suggestions {
                id: 7,
                typed: 2,
                items: Vec::new(),
                more: true,
            },
        ),
    ]
}

fn golden_search() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, Match};
    let act = |serial, query: &str, regex| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: 7,
            revision: 0,
            action: Action::Search {
                query: query.into(),
                case: true,
                whole: false,
                regex,
            },
        }))
    };
    let delta = |seq, through, change| {
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: seq - 1,
            seq,
            through,
            changes: vec![change],
        }))
    };
    vec![
        act(3, "fn", false),
        delta(
            14,
            3,
            Change::Matches {
                id: 7,
                revision: 4,
                matches: vec![
                    Match {
                        from: (0, 0),
                        to: (0, 2),
                    },
                    Match {
                        from: (11, 4),
                        to: (12, 1),
                    },
                ],
                invalid: None,
            },
        ),
        act(4, "(fn", true),
        delta(
            15,
            4,
            Change::Matches {
                id: 7,
                revision: 4,
                matches: Vec::new(),
                invalid: Some("unclosed group".into()),
            },
        ),
        act(5, "", false),
    ]
}

/// A question whose answer that can't be taken back waits, and an answer to it with how long
/// the window had shown it (1.35).
fn golden_answer_seen() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Button, Change, Delta, Question};
    let button = |label: &str, waits| Button {
        label: label.into(),
        destructive: false,
        waits,
    };
    vec![
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 15,
            seq: 16,
            through: 5,
            changes: vec![Change::Question(Question {
                id: 31,
                title: "Save changes to a.txt?".into(),
                detail: "Your changes are lost if you don't save them.".into(),
                buttons: vec![
                    button("Save", false),
                    button("Don't Save", true),
                    button("Cancel", false),
                ],
                default: Some(0),
                cancel: Some(2),
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 6,
            target: 31,
            revision: 0,
            action: Action::AnswerSeen { index: 1, ms: 412 },
        })),
    ]
}

/// Find's Replace on the match the bar is on, and Replace All (1.39).
fn golden_replace() -> Vec<Either> {
    use cellix_wire::state::{Act, Action};
    let replace = |serial, only| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: 31,
            revision: 4,
            action: Action::Replace {
                query: "c(o+)unt".into(),
                case: true,
                whole: false,
                regex: true,
                with: "t$1tal".into(),
                only,
            },
        }))
    };
    vec![replace(4, Some((12, 18))), replace(5, None)]
}

/// The view's key bindings in the shell (1.38): what the person set or imported, each
/// command's title with its keys, in place of the defaults.
fn golden_bindings() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, Shell, Tab};
    let mut keybindings = std::collections::BTreeMap::new();
    keybindings.insert(
        "Preferences: Open Settings".to_string(),
        vec!["Ctrl+Shift+8".to_string()],
    );
    keybindings.insert("Edit: Undo".to_string(), Vec::new());
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 9,
        base: 17,
        seq: 18,
        through: 8,
        changes: vec![Change::Shell(Shell {
            revision: 6,
            tabs: vec![Tab {
                id: 7,
                label: "main.rs".into(),
                path: "src/main.rs".into(),
                ..Tab::default()
            }],
            active: Some(7),
            keybindings,
            ..Shell::default()
        })],
    }))]
}

/// The workspace's problems in the shell (1.42): its errors, and the rest.
fn golden_problems() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, Shell};
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 9,
        base: 18,
        seq: 19,
        through: 8,
        changes: vec![Change::Shell(Shell {
            revision: 7,
            problems: (2, 5),
            ..Shell::default()
        })],
    }))]
}

/// The server shows the window its setup draft. The window sends edits with Next.
fn golden_setup() -> Vec<Either> {
    use cellix_wire::setup::{
        Deliverable, Field, Gesture, Hit, Kind, Origin, Page, Press, Seen, Shown, Step,
    };
    use cellix_wire::state::{Act, Action, Change, Delta, SETUP};
    let shown = Shown {
        folder: "~/invoice".into(),
        name: "invoice".into(),
        step: Step::Outcome,
        origin: Origin::New,
        state: String::new(),
        objective: String::new(),
        kinds: vec![Kind::Engineering],
        deliverable: Deliverable::Experiments,
        criteria: vec!["A passing check".into()],
        lead: None,
        workflow: String::new(),
        recommended: String::new(),
        stages: vec![],
        proposal: None,
        criterion: None,
        editing: None,
        start_lead: true,
        focus: Some(Hit::Field(Field::Objective)),
        note: None,
        refused: None,
        set_aside: false,
        scanning: false,
        scanner: true,
        seen: Seen {
            docs: true,
            paths: vec!["README.md".into()],
            hints: vec![],
        },
        starting: false,
        team_note: None,
        work_note: None,
        lead_failed: false,
        lead_why: None,
        settings_open: false,
        manage: None,
        ask: None,
        reason: String::new(),
        team: vec![],
        team_agents: vec![],
        plan: None,
        give_as: Default::default(),
    };
    vec![
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 2,
            seq: 3,
            through: 0,
            changes: vec![Change::Setup(Box::new(Page {
                revision: 3,
                shown,
                menu: None,
            }))],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 1,
            target: SETUP,
            revision: 3,
            action: Action::Setup(Box::new(Press {
                edits: vec![(Field::Objective, "Test the app".into())],
                gesture: Gesture::Press(Hit::Next),
            })),
        })),
    ]
}

/// Review's diff page in a state window (1.49, #134): its head offered, the window's watch of
/// its first rows, the rows, an edit that appends one and cuts what's past it, a watch at the
/// new revision, its colours, and that it went.
fn golden_review() -> Vec<Either> {
    use cellix_wire::page::{Edit, Edits, Fill, Head};
    use cellix_wire::review::{Basis, DiffHead, Hunk, HunkHead, Row, RowKind, Side};
    use cellix_wire::state::{Change, Delta, Lines, Run, Token, Watch};
    const PAGE: u64 = 40;
    let side = |number, text: &str| Side {
        number,
        text: text.into(),
        changed: vec![(0, 3)],
        moved: false,
    };
    let head = |revision, rows, drawn| Head {
        id: PAGE,
        revision,
        rows,
        of: DiffHead {
            said: Some(Box::new(cellix_wire::review::Said {
                mine: vec![cellix_wire::review::SaidLine {
                    line: 5,
                    removed: true,
                    text: "Why this?".into(),
                }],
                suggested: vec![cellix_wire::review::Suggested {
                    id: 7,
                    line: 3,
                    by: "Codex".into(),
                    kind: "question".into(),
                    text: "Say why".into(),
                }],
            })),
            around: Some(Box::new(cellix_wire::review::Around {
                revision: 2,
                turns: vec![cellix_wire::review::Turn {
                    commit: "abc123".into(),
                    number: 1,
                    label: "Bound the queue".into(),
                }],
                base: Some("abc123".into()),
                until: None,
                waiting: vec![cellix_wire::review::Waiting {
                    at: 5,
                    agent: "Codex".into(),
                    text: "Add a test".into(),
                    commit: "abc123".into(),
                    until: Some("def456".into()),
                    files: 2,
                }],
                tests: vec![cellix_wire::review::Ran {
                    command: "cargo test".into(),
                    passed: true,
                }],
                evidence: vec![cellix_wire::review::Evidence {
                    at: 6,
                    agent: "Codex".into(),
                    file: ".cellix/evidence/6-shot.png".into(),
                    note: "The list".into(),
                }],
                agents: vec!["Codex".into(), "Claude Code".into()],
                authors: vec![(0, vec![0, 1])],
                stats: vec![(0, 3, 1)],
                staged: 1,
                worktrees: vec![cellix_wire::review::Worktree {
                    agent: "Codex".into(),
                    branch: "agent/codex".into(),
                    changes: Vec::new(),
                }],
                work: Some(cellix_wire::review::Work {
                    agent: "Codex".into(),
                    into: "main".into(),
                    unread: vec![1],
                }),
            })),
            asking: Some(cellix_wire::review::DiscardAsk {
                number: 17,
                with_reason: true,
                reject: true,
            }),
            undo: Some(cellix_wire::review::Undo {
                number: 16,
                path: "src/lib.rs".into(),
                label: "Change 1".into(),
            }),
            files: Some(cellix_wire::review::Files {
                revision: 4,
                selected: 0,
                changes: ["src/main.rs", "src/lib.rs"]
                    .map(|path| cellix_wire::review::Change {
                        path: path.into(),
                        status: 'M',
                        carried: true,
                    })
                    .into(),
            }),
            carried: true,
            path: "src/main.rs".into(),
            basis: Basis::Turn {
                commit: "abc123".into(),
                until: None,
            },
            title: "Since the agent's turn".into(),
            hunks: vec![HunkHead {
                hunk: Hunk {
                    old_start: 0,
                    old_len: 1,
                    new_start: 0,
                    new_len: 2,
                },
                label: "fn main() {".into(),
                kept: false,
            }],
            new_lines: 3,
            drawn,
        },
    };
    let delta = |seq, through, change| {
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: seq - 1,
            seq,
            through,
            changes: vec![change],
        }))
    };
    let watch = |generation, revision| {
        Either::Client(ClientMsg::Watch(Watch {
            id: PAGE,
            generation,
            ranges: vec![Lines::new(0, 40)],
            need: vec![Lines::new(0, 40)],
            resolution: 0,
            revision,
        }))
    };
    let changed = Row::Line {
        left: Some(side(1, "    old();")),
        right: Some(side(1, "    new();")),
        kind: RowKind::Changed,
    };
    let added = Row::Line {
        left: None,
        right: Some(side(2, "    more();")),
        kind: RowKind::Added,
    };
    vec![
        delta(20, 9, Change::DiffHead(Box::new(head(1, 2, 4)))),
        watch(1, 1),
        delta(
            21,
            9,
            Change::DiffRows(Fill {
                reset: 0,
                id: PAGE,
                revision: 1,
                generation: 1,
                first: 0,
                rows: vec![(1, Row::Header(0)), (2, changed)],
            }),
        ),
        delta(
            22,
            9,
            Change::DiffEdits(Box::new(Edits {
                from: 1,
                edits: vec![Edit::Truncate { rows: 2 }, Edit::Append(vec![(3, added)])],
                head: head(2, 3, 5),
            })),
        ),
        watch(2, 2),
        delta(
            23,
            10,
            Change::DiffColours {
                id: PAGE,
                revision: 2,
                rows: vec![(
                    3,
                    Vec::new(),
                    vec![Run {
                        start: 4,
                        end: 8,
                        token: Token::Function,
                    }],
                )],
            },
        ),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 11,
            target: PAGE,
            revision: 2,
            action: cellix_wire::state::Action::ReviewFile { list: 4, index: 1 },
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 12,
            target: PAGE,
            revision: 2,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::AskDiscard {
                header: 1,
                ms: 425,
            }),
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 12,
            target: PAGE,
            revision: 2,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::AskReject {
                ms: 425,
            }),
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 13,
            target: PAGE,
            revision: 2,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::AnswerDiscard {
                number: 17,
                reason: Some("superseded".into()),
            }),
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 14,
            target: PAGE,
            revision: 2,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::UndoDiscard {
                number: 16,
            }),
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 15,
            target: PAGE,
            revision: 3,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::DecideHunk {
                header: 1,
                ms: 460,
                accept: true,
            }),
        })),
        Either::Client(ClientMsg::Act(cellix_wire::state::Act {
            epoch: 9,
            serial: 16,
            target: PAGE,
            revision: 3,
            action: cellix_wire::state::Action::Review(cellix_wire::review::Press::DecideAll {
                ms: 470,
                accept: false,
            }),
        })),
        delta(24, 15, Change::Gone(PAGE)),
    ]
}

/// Rows of a diff page that name the snapshot they follow (1.49, `Fill::reset`), which
/// `golden_review` leaves out: a server names it in every one it sends.
#[test]
fn rows_that_name_their_snapshot_are_written_as_1_49_wrote_them() {
    use cellix_wire::page::Fill;
    use cellix_wire::review::Row;
    use cellix_wire::state::{Change, Delta};
    let msg = ServerMsg::Delta(Delta {
        epoch: 9,
        base: 20,
        seq: 21,
        through: 9,
        changes: vec![Change::DiffRows(Fill {
            id: 40,
            revision: 1,
            generation: 1,
            reset: 19,
            first: 0,
            rows: vec![(1, Row::Header(0))],
        })],
    });
    let mut bytes = Vec::new();
    cellix_wire::write(&mut bytes, &msg, false).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/wire-1.49-reset.bin");
    if std::env::var("CELLIX_WIRE_BLESS").as_deref() == Ok("1") {
        std::fs::write(&path, &bytes).unwrap();
    }
    let held = std::fs::read(&path).expect("blessed with CELLIX_WIRE_BLESS=1");
    assert!(held == bytes, "the bytes of `Fill::reset` changed");
    let cellix_wire::Incoming::Msg(payload) = cellix_wire::read(&mut &held[..]).unwrap() else {
        panic!("not a message");
    };
    assert_eq!(cellix_wire::decode::<ServerMsg>(&payload).unwrap(), msg);
}

/// Keep on a hunk of Review's page (1.52), which `golden_review` leaves out: the page, the
/// revision it was shown at, the hunk by its header's row, and how long the button had stood.
#[test]
fn a_press_on_review_is_written_as_1_52_wrote_it() {
    use cellix_wire::review::Press;
    use cellix_wire::state::{Act, Action};
    let msg = ClientMsg::Act(Act {
        epoch: 9,
        serial: 12,
        target: 40,
        revision: 2,
        action: Action::Review(Press::Keep {
            header: 1,
            ms: 1200,
        }),
    });
    let mut bytes = Vec::new();
    cellix_wire::write(&mut bytes, &msg, false).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/wire-1.52-press.bin");
    if std::env::var("CELLIX_WIRE_BLESS").as_deref() == Ok("1") {
        std::fs::write(&path, &bytes).unwrap();
    }
    let held = std::fs::read(&path).expect("blessed with CELLIX_WIRE_BLESS=1");
    assert!(held == bytes, "the bytes of a press on Review changed");
    let cellix_wire::Incoming::Msg(payload) = cellix_wire::read(&mut &held[..]).unwrap() else {
        panic!("not a message");
    };
    assert_eq!(cellix_wire::decode::<ClientMsg>(&payload).unwrap(), msg);
}

fn golden_badge() -> impl Iterator<Item = Either> {
    [
        Either::Server(ServerMsg::Snapshot(cellix_wire::state::Snapshot {
            epoch: 3,
            seq: 8,
            through: 9,
            objects: vec![cellix_wire::state::Object::TodosDoing(2)],
        })),
        Either::Server(ServerMsg::Delta(cellix_wire::state::Delta {
            epoch: 3,
            base: 8,
            seq: 9,
            through: 9,
            changes: vec![cellix_wire::state::Change::TodosDoing(1)],
        })),
    ]
    .into_iter()
}

/// A file an agent opened at a line, for the window to show (1.107).
fn golden_brought() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta};
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 3,
        base: 20,
        seq: 21,
        through: 9,
        changes: vec![Change::Brought {
            id: 8,
            line: Some(12),
        }],
    }))]
}

/// Brackets among a line's colours, and the lines changed since the last commit (1.107).
fn golden_margin() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, Edited, EditedLines, Run, Token};
    let run = |start, token| Run {
        start,
        end: start + 1,
        token,
    };
    let lines = |first, lines, how| EditedLines { first, lines, how };
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 3,
        base: 21,
        seq: 22,
        through: 9,
        changes: vec![
            Change::Colours {
                id: 8,
                revision: 4,
                lines: vec![(
                    2,
                    vec![
                        run(0, Token::Bracket(0)),
                        run(1, Token::Bracket(1)),
                        run(2, Token::Stray),
                    ],
                )],
            },
            Change::Edited {
                id: 8,
                revision: 4,
                lines: vec![
                    lines(1, 3, Edited::Added),
                    lines(6, 1, Edited::Modified),
                    lines(9, 1, Edited::DeletedAbove),
                ],
            },
        ],
    }))]
}

fn golden_preview() -> Vec<Either> {
    use cellix_wire::preview::{Book, Fill, Head, Kind, Page, Side, State, Word};
    use cellix_wire::state::{Change, Delta, Lines, Object, Shell, Snapshot, Tab, Watch};
    let shell = Shell {
        revision: 4,
        active: Some(31),
        tabs: vec![Tab {
            id: 31,
            label: "study.pdf".into(),
            preview: Some(Kind::Pdf),
            ..Tab::default()
        }],
        preview: Some(Box::new(Side {
            id: 32,
            label: "plot.png".into(),
            kind: Kind::Image,
        })),
        ..Shell::default()
    };
    let mut head = Head {
        id: 31,
        revision: 1,
        rows: 0,
        of: Book {
            state: State::Reading,
            sizes: vec![],
            detail: String::new(),
        },
    };
    let snapshot = Snapshot {
        epoch: 9,
        seq: 4,
        through: 1,
        objects: vec![
            Object::Shell(Box::new(shell)),
            Object::Preview {
                head: Box::new(head.clone()),
                fills: vec![],
            },
        ],
    };
    head.revision = 2;
    head.rows = 1;
    head.of.state = State::Ready;
    head.of.sizes.push((612., 792.));
    vec![
        Either::Server(ServerMsg::Snapshot(Snapshot {
            epoch: 9,
            seq: 3,
            through: 0,
            objects: vec![Object::Shell(Box::new(Shell {
                revision: 3,
                tabs: vec![Tab {
                    id: 7,
                    label: "notes.txt".into(),
                    ..Tab::default()
                }],
                ..Shell::default()
            }))],
        })),
        Either::Server(ServerMsg::Snapshot(snapshot)),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 4,
            seq: 5,
            through: 1,
            changes: vec![Change::PreviewHead(Box::new(head))],
        })),
        Either::Client(ClientMsg::Watch(Watch {
            id: 31,
            generation: 2,
            resolution: 1024,
            revision: 2,
            ranges: vec![Lines::new(0, 1)],
            need: vec![Lines::new(0, 1)],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 5,
            seq: 6,
            through: 1,
            changes: vec![Change::PreviewRows(Fill {
                id: 31,
                revision: 2,
                generation: 2,
                reset: 4,
                first: 0,
                rows: vec![(
                    8192,
                    Page {
                        bitmap: Some(71),
                        detail: String::new(),
                        words: vec![Word {
                            text: "Results".into(),
                            bounds: [30., 14., 74., 26.],
                        }],
                    },
                )],
            })],
        })),
        Either::Client(ClientMsg::Watch(Watch {
            id: 31,
            generation: 3,
            resolution: 1360,
            revision: 2,
            ranges: vec![Lines::new(0, 1)],
            need: vec![],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 6,
            seq: 7,
            through: 1,
            changes: vec![Change::PreviewBitmap(cellix_wire::preview::Bitmap {
                id: 31,
                revision: 2,
                generation: 3,
                reset: 4,
                index: 0,
                bitmap: 72,
            })],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 7,
            seq: 8,
            through: 1,
            changes: vec![
                Change::Shell(Shell {
                    revision: 5,
                    tabs: vec![Tab {
                        id: 31,
                        label: "study.pdf".into(),
                        preview: Some(Kind::Unknown),
                        ..Tab::default()
                    }],
                    ..Shell::default()
                }),
                Change::PreviewHead(Box::new(Head {
                    id: 31,
                    revision: 3,
                    rows: 0,
                    of: Book {
                        state: State::Unknown,
                        sizes: vec![],
                        detail: String::new(),
                    },
                })),
            ],
        })),
    ]
}

/// The person's own layouts of the side pane: listed, one saved and one's sessions started (1.107).
fn golden_layouts() -> Vec<Either> {
    use cellix_wire::layouts::{List, Press, Save, Saved};
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL, Shell};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::Layouts(press),
        }))
    };
    vec![
        act(
            6,
            Press::Save(Box::new(Save {
                name: "Review day".into(),
                start: true,
                default: false,
                cuts: vec![(0, true, 60), (1, false, 50)],
                width: Some(74),
                under: true,
                height: Some(18),
                agents: false,
                groups: vec![(50, 0), (51, 2)],
            })),
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 5,
            seq: 6,
            through: 6,
            changes: vec![Change::Shell(Shell {
                revision: 7,
                layouts: Box::new(List {
                    saved: vec![
                        Saved {
                            name: "Review day".into(),
                            cuts: vec![(0, true, 60), (1, false, 50)],
                            width: Some(74),
                            under: true,
                            height: Some(18),
                            agents: false,
                            starts: vec![0, 2],
                        },
                        Saved {
                            name: "All agents".into(),
                            agents: true,
                            ..Default::default()
                        },
                    ],
                    opened: 3,
                    standing: Some(Box::new(cellix_wire::layouts::Standing {
                        layout: 3,
                        cuts: vec![(0, false, 50)],
                        zoom: false,
                        agents: false,
                        width: Some(74),
                        under: true,
                        height: Some(18),
                        groups: vec![(41, 0), (42, 1)],
                        front: vec![(0, 41), (1, 42)],
                    })),
                }),
                ..Default::default()
            })],
        })),
        act(
            7,
            Press::Start {
                name: "Review day".into(),
                groups: vec![2],
            },
        ),
    ]
}

// 1.107 is still unshipped. Include the visible page watch and the
// bitmap references beside the notebook's words in this minor.
fn golden_figures() -> Vec<Either> {
    use cellix_wire::figures::{Picture, Shown, Slot, Source, Want, Watch};
    use cellix_wire::state::{Change, Delta};
    let want = |source| Want {
        id: 33,
        revision: 6,
        slot: Slot { source, width: 900 },
    };
    let visible = vec![
        want(Source::Project {
            line: 3,
            digest: 72,
        }),
        want(Source::Printed {
            cell: 1,
            output: 4,
            stamp: 9,
        }),
    ];
    vec![
        Either::Client(ClientMsg::WatchFigures(Watch {
            generation: 1,
            visible,
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 23,
            seq: 24,
            through: 9,
            changes: vec![Change::Figures(Shown {
                generation: 1,
                pictures: vec![
                    None,
                    Some(Picture {
                        bitmap: 87,
                        width: 900,
                        height: 600,
                        ink: false,
                    }),
                ],
                notes: vec![],
            })],
        })),
        Either::Client(ClientMsg::WatchFigures(Watch {
            generation: 2,
            visible: vec![],
        })),
    ]
}

/// What a paper's page needs, and pictures of the two kinds only a paper has (1.107).
fn golden_paper() -> Vec<Either> {
    use cellix_wire::figures::{Note, Picture, Shown, Slot, Source, Want, Watch};
    use cellix_wire::paper::{Counters, Macro, Paper, Theorem};
    use cellix_wire::state::{Change, Delta};
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let counters = Counters {
        sections: [0, 2, 1, 0],
        equations: 4,
        theorems: vec![("claim".into(), 3)],
        appendix: true,
        ..Counters::default()
    };
    let want = |source| Want {
        id: 33,
        revision: 6,
        slot: Slot { source, width: 700 },
    };
    vec![
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 24,
            seq: 25,
            through: 9,
            changes: vec![
                Change::Paper(Box::new(Paper {
                    id: 33,
                    start: Some(Counters::default()),
                    after: vec![("parts/method.tex".into(), counters)],
                    macros: vec![Macro {
                        name: "\\loss".into(),
                        arguments: 1,
                        body: "\\mathcal{L}_{#1}".into(),
                    }],
                    theorems: vec![Theorem {
                        name: "claim".into(),
                        title: "Claim".into(),
                        counter: "claim".into(),
                        numbered: true,
                    }],
                    labels: vec![pair("sec:met", "2")],
                    citations: vec![pair("knuth84", "Knuth, 1984")],
                    cited: vec!["knuth84".into()],
                    style: "unsrt".into(),
                    references: vec![pair("knuth84", "Knuth. 1984. The TeXbook.")],
                })),
                Change::Spelling(cellix_wire::state::Spelling {
                    id: 33,
                    revision: 6,
                    flags: vec![cellix_wire::state::Flag {
                        start: 20,
                        end: 29,
                        spelling: true,
                        fixes: vec!["misspelled".into()],
                    }],
                }),
                Change::ProblemWords {
                    id: 33,
                    revision: 6,
                    words: vec![(3, "Undefined control sequence".into())],
                },
                Change::Folds {
                    id: 33,
                    revision: 6,
                    folds: vec![cellix_wire::state::Fold {
                        start: 4,
                        end: 9,
                        closed: true,
                        key: 77,
                    }],
                },
                Change::Hints {
                    id: 33,
                    revision: 6,
                    hints: vec![cellix_wire::state::Hint {
                        at: 12,
                        label: ": u8".into(),
                    }],
                },
                Change::Language {
                    serial: 34,
                    result: Ok(cellix_wire::state::LanguageAnswer::Signature(Some(
                        cellix_wire::state::Signature {
                            label: "fn add(a: u8)".into(),
                            active: Some((7, 12)),
                            parameter_doc: "The first.".into(),
                            documentation: "Adds.".into(),
                            index: 0,
                            count: 1,
                        },
                    ))),
                },
                Change::Language {
                    serial: 32,
                    result: Ok(cellix_wire::state::LanguageAnswer::References {
                        word: "next".into(),
                        hits: vec![cellix_wire::state::ProjectMatch {
                            path: "src/main.rs".into(),
                            line: 3,
                            column: 4,
                            len: 0,
                            text: "fn next() {}".into(),
                        }],
                        limited: false,
                    }),
                },
            ],
        })),
        Either::Client(ClientMsg::WatchFigures(Watch {
            generation: 3,
            visible: vec![
                want(Source::Graphic {
                    line: 15,
                    digest: 72,
                }),
                want(Source::Drawn {
                    first: 20,
                    last: 24,
                    digest: 73,
                }),
            ],
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 25,
            seq: 26,
            through: 9,
            changes: vec![Change::Figures(Shown {
                generation: 3,
                pictures: vec![
                    Some(Picture {
                        bitmap: 88,
                        width: 700,
                        height: 300,
                        ink: true,
                    }),
                    None,
                    None,
                    None,
                ],
                notes: vec![
                    (1, Note::Drawing),
                    (2, Note::Failed("Undefined control sequence".into())),
                    (3, Note::Missing),
                ],
            })],
        })),
    ]
}

fn golden_notebook() -> Vec<Either> {
    use cellix_wire::notebook::{Cell, Cells, Doing, Kernel, Kind, Output, Press};
    use cellix_wire::state::{Act, Action, Change, Delta};
    let ran = Cell {
        count: Some(41),
        running: false,
        outputs: vec![
            Output {
                text: "[Image]".into(),
                picture: Some((4, 9)),
                ..Output::default()
            },
            Output {
                kind: Kind::Text,
                text: "epoch one".into(),
                picture: None,
                more: 60,
            },
            Output {
                kind: Kind::Error,
                text: "Boom".into(),
                picture: None,
                more: 0,
            },
        ],
    };
    let waits = Cell {
        running: true,
        ..Cell::default()
    };
    let told = |whole, cells| {
        Change::Notebook(Cells {
            id: 33,
            whole,
            cells,
            kernel: whole.then(|| Kernel {
                name: "python3".into(),
                language: "python".into(),
                doing: Doing::Running(2),
            }),
        })
    };
    let press = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: 33,
            revision: 4,
            action: Action::Cells(press),
        }))
    };
    let run = Press::Run { line: 7, code: 99 };
    vec![
        // The page menu joined the unshipped 1.107. Older links never send this.
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 29,
            target: 33,
            revision: 4,
            action: Action::Mention { from: 6, to: 55 },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 30,
            target: 33,
            revision: 4,
            action: Action::Standing { from: 6, to: 55 },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 30,
            target: 33,
            revision: 4,
            action: Action::Browsing { clear: false },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 30,
            target: 33,
            revision: 4,
            action: Action::PageLink { at: 6, copy: false },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 32,
            target: 33,
            revision: 4,
            action: Action::Language {
                at: 6,
                ask: cellix_wire::state::LanguageAsk::Rename("next".into()),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 33,
            target: 33,
            revision: 4,
            action: Action::ApplyFix {
                serial: 32,
                index: 1,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 31,
            target: 42,
            revision: 0,
            action: Action::Revive("Resume".into()),
        })),
        press(30, run),
        press(31, Press::Interrupt),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 22,
            seq: 23,
            through: 9,
            changes: vec![
                told(true, vec![(1, ran), (2, waits)]),
                told(false, vec![(2, Cell::default())]),
            ],
        })),
    ]
}

// Private side questions joined 1.107 before release. Earlier links get none.
fn golden_ask() -> Vec<Either> {
    use cellix_wire::ask::{Answer, Ask, Cli, Event};
    use cellix_wire::state::{Act, Action, Change, Delta};
    let press = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: 33,
            revision: 4,
            action,
        }))
    };
    vec![
        press(1, Action::Ask(Ask::Agent)),
        press(
            2,
            Action::Ask(Ask::Start {
                copy_of: Some(1),
                from: 4,
                to: 8,
                question: "Define".into(),
            }),
        ),
        press(
            3,
            Action::Ask(Ask::Follow {
                turn: 2,
                question: "Why?".into(),
            }),
        ),
        press(4, Action::CancelAsk { turn: 3 }),
        press(5, Action::Ask(Ask::Integrations)),
        press(7, Action::Ask(Ask::Comment { turn: 2 })),
        press(
            8,
            Action::Ask(Ask::Page {
                page: 3,
                quote: String::new(),
                region: Some([0.1, 0.2, 0.5, 0.6]),
                question: "Explain".into(),
            }),
        ),
        press(9, Action::Ask(Ask::Keep { turn: 8 })),
        press(
            6,
            Action::Ask(Ask::Open {
                turn: 2,
                address: "https://example.com".into(),
            }),
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 2,
            seq: 3,
            through: 3,
            changes: [
                Event::Agent {
                    cli: Ok(Cli::Claude),
                    copy: true,
                },
                Event::Comment(7),
                Event::Kept("Kept in a.pdf's Document Notes".into()),
                Event::Local,
                Event::Started(Cli::Claude),
                Event::Doing("Reading".into()),
                Event::Text {
                    at: 0,
                    words: "abc".into(),
                },
                Event::Text {
                    at: 3,
                    words: "é".into(),
                },
                Event::Done,
                Event::Failed {
                    why: "Stopped".into(),
                    sign_in: false,
                },
            ]
            .into_iter()
            .map(|event| Change::Ask(Answer { turn: 2, event }))
            .collect(),
        })),
    ]
}

fn golden_vim() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, Shell};
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 3,
        base: 21,
        seq: 22,
        through: 9,
        changes: vec![Change::Shell(Shell {
            revision: 6,
            vim: true,
            ..Default::default()
        })],
    }))]
}

fn golden_source() -> Vec<Either> {
    use cellix_wire::source::{Choice, Entry, List, MOST_ROWS, Press};
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL};
    let act = |serial, target, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target,
            revision: 4,
            action,
        }))
    };
    let list = List {
        generation: 10,
        revision: 4,
        entries: vec![Entry {
            path: "queue.rs".into(),
            old: None,
            index: ' ',
            worktree: 'M',
            carried: true,
        }],
        ..List::default()
    };
    vec![
        act(
            10,
            SHELL,
            Action::WatchSource {
                rows: MOST_ROWS as u32,
            },
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 8,
            seq: 9,
            through: 10,
            changes: vec![Change::Source(Box::new(list))],
        })),
        act(11, SHELL, Action::Source(Press::Stage(0))),
        act(
            12,
            35,
            Action::Conflict {
                start: 2,
                choice: Choice::Both,
            },
        ),
        act(
            13,
            SHELL,
            Action::Source(Press::Commit("Settle the merge".into())),
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 9,
            seq: 10,
            through: 13,
            changes: vec![Change::SourceCommitted(13)],
        })),
    ]
}

fn golden_outline() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, OutlineList, OutlineRow};
    let act = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: 35,
            revision: 4,
            action,
        }))
    };
    vec![
        act(9, Action::WatchOutline),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 7,
            seq: 8,
            through: 9,
            changes: vec![Change::Outline(OutlineList {
                id: 35,
                serial: 1,
                rows: vec![
                    OutlineRow {
                        title: "Work".into(),
                        level: 1,
                        line: Some(5),
                    },
                    OutlineRow {
                        title: "Tools".into(),
                        level: 2,
                        line: None,
                    },
                ],
            })],
        })),
        act(
            10,
            Action::PickHeading {
                serial: 1,
                index: 1,
            },
        ),
    ]
}

fn golden_todo_give() -> Vec<Either> {
    use cellix_wire::compass::{GiveTo, Giver};
    use cellix_wire::review::todos::{Give, GiveFrom};
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL};
    vec![
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 9,
            target: SHELL,
            revision: 0,
            action: Action::GiveTodo(Box::new(Give {
                from: GiveFrom::Row {
                    id: "a".into(),
                    version: 2,
                },
                recipient: Giver {
                    label: "Give to Ada".into(),
                    to: GiveTo::Tab(64),
                    note: None,
                    icon: None,
                },
                default: true,
            })),
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 7,
            seq: 8,
            through: 9,
            changes: vec![Change::TodoGiven(9, "Gave #4 to Ada".into())],
        })),
    ]
}

fn golden_todo_links() -> Vec<Either> {
    use cellix_wire::review::todos::CommentLink;
    use cellix_wire::state::{Change, Delta};
    vec![Either::Server(ServerMsg::Delta(Delta {
        epoch: 3,
        base: 6,
        seq: 7,
        through: 9,
        changes: vec![Change::TodoLinks(vec![(
            0,
            CommentLink {
                file: "main.rs".into(),
                comment: 2,
            },
        )])],
    }))]
}

/// Only the dialog fetches the description and discussion (1.96).
fn golden_todo_dialog() -> Vec<Either> {
    use cellix_wire::review::todos::{CommentLink, Detail, Dialog, Edit, Priority, Target};
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::EditTodo(press),
        }))
    };
    vec![
        act(
            6,
            Edit::Open(Target::Existing {
                id: "a".into(),
                version: 1,
            }),
        ),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 3,
            seq: 4,
            through: 6,
            changes: vec![Change::TodoDialog(Box::new(Dialog {
                serial: 6,
                detail: Some(Detail {
                    id: "a".into(),
                    number: 4,
                    text: "Release".into(),
                    description: "Steps".into(),
                    priority: Priority::High,
                    owner: "you".into(),
                    at: 12,
                    comment: Some(CommentLink {
                        file: "main.rs".into(),
                        comment: 2,
                    }),
                }),
            }))],
        })),
        act(
            7,
            Edit::Save {
                serial: 6,
                title: "Test".into(),
                description: "Steps".into(),
                priority: Priority::High,
                owner: None,
            },
        ),
        act(8, Edit::Open(Target::New)),
        act(9, Edit::Cancel { serial: 8 }),
        act(
            10,
            Edit::Open(Target::Child {
                id: "a".into(),
                version: 2,
            }),
        ),
        act(11, Edit::AskDelete { serial: 10 }),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 4,
            seq: 5,
            through: 11,
            changes: vec![Change::TodoRemoval(
                11,
                cellix_wire::review::todos::Removal::Ask(2),
            )],
        })),
        act(
            12,
            Edit::ConfirmDelete {
                serial: 10,
                asked: 11,
            },
        ),
        act(
            13,
            Edit::RemoveRow {
                id: "b".into(),
                version: 3,
            },
        ),
    ]
}

/// Subscribed sidebar rows and versioned actions (1.95).
fn golden_todos() -> Vec<Either> {
    use cellix_wire::review::todos::{Patch, Press, Priority, Row, State};
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::Todo(press),
        }))
    };
    vec![
        act(6, Press::Watch(true)),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 3,
            seq: 4,
            through: 6,
            changes: vec![Change::Todos(Patch {
                reset: true,
                first: 0,
                remove: 0,
                rows: vec![Row {
                    id: "a".into(),
                    version: 1,
                    number: 4,
                    text: "Release".into(),
                    active: String::new(),
                    state: State::Todo,
                    owner: "you".into(),
                    parent: None,
                    priority: Priority::High,
                }],
            })],
        })),
        act(
            7,
            Press::Toggle {
                id: "a".into(),
                version: 1,
            },
        ),
        act(8, Press::Clear(vec![("a".into(), 2)])),
        act(9, Press::Watch(false)),
    ]
}

/// Recent folders followed by recent files (1.94).
fn golden_recent() -> Vec<Either> {
    use cellix_wire::state::{
        Act, Action, Change, Delta, RecentList, RecentPress, RecentRow, SHELL,
    };
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::OpenRecent(press),
        }))
    };
    vec![
        act(6, RecentPress::List),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 3,
            seq: 4,
            through: 6,
            changes: vec![Change::Recent(RecentList {
                serial: 6,
                rows: vec![
                    RecentRow {
                        label: "~/code".into(),
                        folder: true,
                    },
                    RecentRow {
                        label: "~/notes.md".into(),
                        folder: false,
                    },
                ],
            })],
        })),
        act(
            7,
            RecentPress::Pick {
                serial: 6,
                index: 1,
            },
        ),
    ]
}

/// A command choice names the list and its row (1.93).
fn golden_project_tasks() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, SHELL, TaskList, TaskPress, TaskRow};
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::ProjectTask(press, (48, 30)),
        }))
    };
    vec![
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 5,
            target: 7,
            revision: 4,
            action: Action::OpenInBrowser(12),
        })),
        act(6, TaskPress::List),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 3,
            seq: 4,
            through: 6,
            changes: vec![Change::ProjectTasks(TaskList {
                serial: 6,
                builds: false,
                rows: vec![
                    TaskRow::Header("MAKE".into()),
                    TaskRow::Command {
                        label: "build".into(),
                        aside: "make build".into(),
                        default_build: true,
                    },
                ],
            })],
        })),
        act(
            7,
            TaskPress::Pick {
                serial: 6,
                index: 1,
            },
        ),
        act(8, TaskPress::Build),
        act(9, TaskPress::Rerun),
    ]
}

/// Menu choices reference the rows of one offer (1.92).
fn golden_starters() -> Vec<Either> {
    use cellix_wire::state::{
        Act, Action, Change, Delta, SHELL, StartPress, Starter, StarterKind, Starters,
    };
    let act = |serial, press| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial,
            target: SHELL,
            revision: 0,
            action: Action::StartProgram(press),
        }))
    };
    vec![
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 3,
            target: 57,
            revision: 0,
            action: Action::Acp {
                generation: 1,
                press: cellix_wire::state::program::AcpPress::Attach {
                    document: 2,
                    path: "notes.txt".into(),
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 5,
            target: 57,
            revision: 0,
            action: Action::Acp {
                generation: 1,
                press: cellix_wire::state::program::AcpPress::Answer {
                    request: "2.0".into(),
                    choice: cellix_wire::state::program::Choice::Allow,
                    read: 1,
                    ms: 310,
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 6,
            target: 57,
            revision: 0,
            action: Action::Acp {
                generation: 1,
                press: cellix_wire::state::program::AcpPress::Review {
                    edit: 8,
                    keep: false,
                    ms: 410,
                },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 7,
            target: 57,
            revision: 0,
            action: Action::Acp {
                generation: 1,
                press: cellix_wire::state::program::AcpPress::SendWithout { hold: 13, ms: 420 },
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 8,
            target: 57,
            revision: 0,
            action: Action::DropFile("notes.txt".into()),
        })),
        act(4, StartPress::List),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 2,
            seq: 3,
            through: 4,
            changes: vec![
                Change::Starters(Starters {
                    serial: 4,
                    rows: vec![Starter {
                        kind: StarterKind::Role(Some("codex".into())),
                        name: "Tester".into(),
                        detail: Some("Checks changes".into()),
                        available: true,
                    }],
                }),
                Change::Shell(cellix_wire::state::Shell {
                    disabled_starters: cellix_wire::state::DisabledStarters {
                        gemini: true,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            ],
        })),
        act(
            5,
            StartPress::Pick {
                serial: 4,
                index: 0,
            },
        ),
    ]
}

/// Quick Open searches by name and opens only a row of that result (1.91).
fn golden_quick() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, Quick, QuickList, QuickRow};
    let act = |serial, step| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: cellix_wire::state::SHELL,
            revision: 0,
            action: Action::Quick(step),
        }))
    };
    let say = |base, through, change| {
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base,
            seq: base + 1,
            through,
            changes: vec![change],
        }))
    };
    vec![
        say(
            21,
            8,
            Change::Task(Box::new(cellix_wire::task::Page {
                list: vec![cellix_wire::task::Listed {
                    id: "s1@5".into(),
                    name: "Add a route".into(),
                    agent: "Claude Code".into(),
                    turns: 1,
                    waiting: false,
                }],
                plan: Some(cellix_wire::task::Plan {
                    at: 4,
                    text: Some("# Route".into()),
                }),
                in_git: true,
                ..Default::default()
            })),
        ),
        say(
            21,
            8,
            Change::Branches(cellix_wire::branches::List {
                serial: 5,
                rows: vec![("main".into(), "current".into())],
            }),
        ),
        say(
            28,
            8,
            Change::Offers(vec![cellix_wire::offer::Offer {
                file: 4,
                title: "Install Java support?".into(),
                words: "jdtls adds completion, errors and rename. Runs `brew install jdtls`."
                    .into(),
                buttons: vec!["Install".into(), "Not Now".into(), "Never".into()],
                busy: Some(("Installing Java support…".into(), "Keep working.".into())),
            }]),
        ),
        say(
            27,
            8,
            Change::Timeline(cellix_wire::timeline::Told {
                id: 3,
                name: "queue.rs".into(),
                reading: false,
                total: 9,
                commits: vec![cellix_wire::timeline::Commit {
                    hash: "abc123".into(),
                    summary: "Start the queue".into(),
                    time: 1_700_000_000,
                    agent: Some("Codex".into()),
                }],
            }),
        ),
        say(
            26,
            8,
            Change::Map(Box::new(cellix_wire::map::Map {
                id: 3,
                rows: 40,
                lines: 120,
                changed: vec![(
                    2,
                    vec![cellix_wire::map::Bar {
                        x: 10,
                        y: 42,
                        w: 21,
                        token: Some(cellix_wire::state::Token::Keyword),
                    }],
                )],
                edited: Some(Vec::new()),
            })),
        ),
        say(
            25,
            8,
            Change::Synctex(cellix_wire::synctex::Shown {
                id: 9,
                page: 2,
                y: 144.5,
            }),
        ),
        say(
            24,
            8,
            Change::Turns(cellix_wire::turns::Told {
                running: false,
                list: Some(cellix_wire::git::List {
                    serial: 30,
                    hint: "Find in every turn".into(),
                    rows: vec![cellix_wire::git::Row {
                        label: "the refund flow".into(),
                        note: "Ln 12".into(),
                        apart: false,
                    }],
                }),
            }),
        ),
        say(
            23,
            8,
            Change::Context(Box::new(cellix_wire::context::Page {
                serial: 2,
                agent: "Claude Code".into(),
                loaded: true,
                sessions: true,
                wrote: Some(1_790_000_000),
                usage: Some(cellix_wire::context::Usage {
                    window: 1_000_000,
                    total: 118_000,
                    before: 14_000,
                    since: 104_000,
                    parts: [9_000, 3_000, 2_000, 4_000, 100_000],
                }),
                checks: vec![cellix_wire::context::Check {
                    message: "AGENTS.md is cut off".into(),
                    warns: true,
                }],
                instructions: vec![cellix_wire::context::Instruction {
                    name: "AGENTS.md".into(),
                    number: Some(1),
                    scope: "project".into(),
                    lines: 40,
                    exists: true,
                    ..Default::default()
                }],
                items: vec![cellix_wire::context::Item {
                    kind: cellix_wire::context::Kind::Hook,
                    name: "Stop".into(),
                    about: "check.sh".into(),
                    scope: "user".into(),
                }],
                listed: vec![("plugin:review".into(), "Reads comments".into())],
                files: vec![cellix_wire::context::File {
                    name: "app.rs".into(),
                    folder: "src".into(),
                    reads: 2,
                    edited: true,
                    stale: false,
                    tokens: 900,
                }],
            })),
        ),
        say(
            22,
            8,
            Change::Explorer(cellix_wire::explorer::Facts {
                held: true,
                opens: true,
                remote: false,
                transfers: true,
                moving: true,
                heard: true,
            }),
        ),
        say(
            22,
            8,
            Change::Elsewhere(vec!["Also open in Terminal".into()]),
        ),
        say(
            22,
            8,
            Change::Browsing(Some(cellix_wire::state::Browsing {
                words: "Clicking Pay · Cancel".into(),
                running: true,
                emulating: 0,
            })),
        ),
        say(
            21,
            8,
            Change::ReviewName {
                serial: 7,
                name: "review.md".into(),
            },
        ),
        say(
            21,
            8,
            Change::Git(cellix_wire::git::List {
                serial: 6,
                hint: "Drop a stash".into(),
                rows: vec![cellix_wire::git::Row {
                    label: "Halfway".into(),
                    note: "now".into(),
                    apart: true,
                }],
            }),
        ),
        say(
            21,
            8,
            Change::Folders(cellix_wire::folders::List {
                search: 7,
                rows: vec![
                    cellix_wire::folders::Row::Folder {
                        written: "~/dev/queue".into(),
                        name: "queue".into(),
                        note: "running".into(),
                    },
                    cellix_wire::folders::Row::Git(true),
                ],
                selected: 0,
            }),
        ),
        act(
            9,
            Quick::Search {
                here: Some(7),
                text: "lib:3".into(),
                pasted: false,
            },
        ),
        say(
            22,
            9,
            Change::QuickList(QuickList {
                search: 9,
                from: 0,
                rows: vec![
                    QuickRow::File {
                        token: 42,
                        label: "src/lib.rs".into(),
                    },
                    QuickRow::Gap,
                    QuickRow::Symbol {
                        token: 43,
                        name: "push".into(),
                        kind: 12,
                        detail: "Queue".into(),
                        far: Some("functions (1)".into()),
                        preview: Some((3, 4, 8)),
                    },
                ],
                more: false,
                walking: false,
                status: None,
                query: "lib:3".into(),
                needle: "lib".into(),
                place: Some("line 3".into()),
            }),
        ),
        act(
            10,
            Quick::Pick {
                search: 9,
                token: 42,
            },
        ),
        say(
            23,
            10,
            Change::QuickPicked {
                serial: 10,
                id: 8,
                place: Some((3, 1)),
            },
        ),
        act(11, Quick::Close),
    ]
}

/// A warning on a watched line and its removal at the same revision (1.90).
fn golden_diagnostics() -> Vec<Either> {
    use cellix_wire::state::{Change, Delta, ProblemMark};
    [
        vec![ProblemMark {
            line: 3,
            column: 7,
            severity: 2,
        }],
        Vec::new(),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, marks)| {
        let base = 20 + i as u64;
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base,
            seq: base + 1,
            through: 8,
            changes: vec![Change::Diagnostics {
                id: 7,
                revision: 3,
                marks,
            }],
        }))
    })
    .collect()
}

/// The comments' places on a PDF, and a comment made on one of its pages (1.107).
fn golden_marks() -> Vec<Either> {
    use cellix_wire::preview::{Mark, Marks, Note};
    use cellix_wire::review::LineNote;
    use cellix_wire::state::{Act, Action, Change, Delta};
    vec![
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 3,
            base: 30,
            seq: 31,
            through: 9,
            changes: vec![Change::PreviewMarks(Marks {
                id: 12,
                marks: vec![Mark {
                    id: "k3".into(),
                    page: 2,
                    bounds: [0.1, 0.2, 0.4, 0.3],
                    quote: "Second sheet".into(),
                    comment: "Say why".into(),
                    thread: Some(4),
                }],
            })],
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 10,
            target: 12,
            revision: 5,
            action: Action::CommentPage(Note {
                page: 2,
                bounds: [0.0, 0.0, 1.0, 1.0],
                quote: String::new(),
                text: "This figure".into(),
                kind: "question".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 12,
            target: 14,
            revision: 5,
            action: Action::CommentLine(LineNote::Write {
                line: 5,
                removed: true,
                quote: "fn old()".into(),
                text: "Why this?".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 13,
            target: 14,
            revision: 5,
            action: Action::CommentLine(LineNote::Keep {
                id: 7,
                text: "Say why".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 14,
            target: 14,
            revision: 5,
            action: Action::CommentLine(LineNote::Dismiss {
                id: 8,
                text: "Or not".into(),
            }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 15,
            target: 14,
            revision: 5,
            action: Action::CommentLine(LineNote::Open { line: 5 }),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 16,
            target: 12,
            revision: 5,
            action: Action::Learn("cellix".into()),
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 17,
            target: 12,
            revision: 5,
            action: Action::Citations,
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 19,
            target: 12,
            revision: 5,
            action: Action::Marked {
                at: 4,
                remove: 0,
                insert: "{++a++}".into(),
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 18,
            target: 12,
            revision: 5,
            action: Action::Carets {
                from: cellix_wire::state::CaretsFrom::After(17),
                step: cellix_wire::state::CaretStep::Newline,
            },
        })),
        Either::Client(ClientMsg::Act(Act {
            epoch: 3,
            serial: 11,
            target: 12,
            revision: 5,
            action: Action::CommandAt {
                command: "toggle_comment".into(),
                anchor: 40,
                head: 12,
            },
        })),
    ]
}

/// What the status bar says of a file, on its tab in the shell (1.89): its language, its
/// indent, that it ends with a newline and that its changes are tracked.
fn golden_facts() -> Vec<Either> {
    use cellix_wire::state::{Act, Action, Change, Delta, Facts, Match, Shell, Tab, Words};
    vec![
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 8,
            target: 7,
            revision: 3,
            action: Action::CountWords(Some(vec![Match {
                from: (0, 0),
                to: (0, 3),
            }])),
        })),
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: 19,
            seq: 20,
            through: 8,
            changes: vec![
                Change::Shell(Shell {
                    revision: 8,
                    tabs: vec![Tab {
                        id: 7,
                        label: "notes.md".into(),
                        path: "notes.md".into(),
                        facts: Some(Facts {
                            language: "Markdown".into(),
                            tabs: false,
                            indent: 2,
                            final_newline: true,
                            tracking: true,
                            writing: true,
                            wrap: true,
                            sticky: 5,
                            served: true,
                            formats: true,
                            map: true,
                            read_only: true,
                        }),
                        ..Tab::default()
                    }],
                    ..Shell::default()
                }),
                Change::Words(Words {
                    serial: 8,
                    revision: 3,
                    total: 11,
                    selected: Some(1),
                    paper: false,
                }),
            ],
        })),
    ]
}

/// Settings in a state window (1.37): the page the server sends, whole as it changed, a
/// press on it that changes a setting, another with a word, one on a row by its place with the
/// revision of the list as it was painted (1.43), its close, and that it went.
fn golden_settings() -> Vec<Either> {
    use cellix_wire::settings::{
        CustomAgent, EditorView, Found, List, Plan, Press, Preview, Section, Shortcut, Shown,
        Values,
    };
    use cellix_wire::state::{Act, Action, Change, Delta, SETTINGS};
    let act = |serial, action| {
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial,
            target: SETTINGS,
            revision: 0,
            action,
        }))
    };
    let delta = |seq, through, change| {
        Either::Server(ServerMsg::Delta(Delta {
            epoch: 9,
            base: seq - 1,
            seq,
            through,
            changes: vec![change],
        }))
    };
    let shown = Shown {
        values: Values {
            theme: "dark".into(),
            row_height: "standard".into(),
            interface_size: 100,
            font: cellix_render::CodeFont::default(),
            side_pane: "right".into(),
            keymap: "simple".into(),
            smooth_scroll: true,
            motion: true,
            minimap: false,
            view: EditorView {
                bracket_pairs: true,
                word_wrap: false,
                sticky_scroll: true,
            },
            inlay_hints: true,
            format_on_save: false,
            reading_width: true,
            cursor_blink: true,
            auto_save: "off".into(),
            notify: true,
            default_agent: "auto".into(),
            compass_summaries: "1".into(),
            custom_agents: vec!["claude-ds".into()],
        },
        found: Found {
            claude: true,
            claude_installed: true,
            servers: vec![true, false],
            plans: vec![
                Plan::Run {
                    shell: "brew install marksman".into(),
                    says: "Runs brew install marksman".into(),
                },
                Plan::Needs {
                    says: "Needs .NET SDK".into(),
                    copy: None,
                },
            ],
            ..Found::default()
        },
        desktop: true,
        browser: true,
        agents: vec![CustomAgent {
            name: "claude-ds".into(),
            command: "claude-ds".into(),
            like: "claude".into(),
        }],
        runners: vec![("codex-fast".into(), "codex".into())],
        missing: Vec::new(),
        disabled: vec!["gemini".into()],
        shortcuts: vec![Shortcut {
            name: "Preferences: Open Settings".into(),
            keys: vec!["Ctrl+Shift+8".into()],
            user: true,
        }],
        layouts: vec!["Two up".into()],
        previews: vec![Preview {
            panes: vec![cellix_render::Rect::new(0, 0, 4, 3)],
            file: Some(cellix_render::Rect::new(0, 0, 4, 3)),
        }],
        layout_default: 0,
        note: "Saved".into(),
        installing: Some(Press::InstallServer(1)),
        failed: None,
        recording: None,
        opened: 2,
        section: Some(Section::Appearance),
        scope: Some(cellix_wire::SettingsScope::Window),
    };
    // A row named by its place goes with the revision of its list as painted (1.43).
    let painted = shown.revision(List::Layouts);
    vec![
        delta(16, 5, Change::Settings(Box::new(shown))),
        act(6, Action::Settings(Press::Minimap)),
        act(7, Action::Settings(Press::Theme("light".into()))),
        act(7, Action::Settings(Press::UseFont("Menlo".into()))),
        act(7, Action::Settings(Press::UseFontSize(18))),
        act(
            7,
            Action::Settings(Press::RecordKey {
                key: cellix_wire::Key::Char('r'),
                mods: cellix_wire::Mods {
                    ctrl: true,
                    alt: true,
                    ..Default::default()
                },
            }),
        ),
        act(
            8,
            Action::Settings(Press::SaveAgent {
                editing: Some(0),
                runner: cellix_wire::settings::CustomAgent {
                    name: "Quick".into(),
                    command: "codex-quick".into(),
                    like: "codex".into(),
                },
            }),
        ),
        act(
            9,
            Action::Settings(Press::SetAgent {
                key: "Quick".into(),
                enabled: false,
            }),
        ),
        Either::Client(ClientMsg::Act(Act {
            epoch: 9,
            serial: 8,
            target: SETTINGS,
            revision: painted,
            action: Action::Settings(Press::LayoutDefault(0)),
        })),
        act(9, Action::Close),
        delta(17, 9, Change::Gone(SETTINGS)),
    ]
}

#[test]
fn the_state_conversation_reads_back_as_it_was_written() {
    for msg in golden_state()
        .into_iter()
        .chain(golden_tree())
        .chain(golden_program())
        .chain(golden_colours())
        .chain(golden_compass())
        .chain(golden_open_from())
        .chain(golden_search())
        .chain(golden_suggest())
        .chain(golden_answer_seen())
        .chain(golden_settings())
        .chain(golden_bindings())
        .chain(golden_compass_open())
        .chain(golden_replace())
        .chain(golden_give())
        .chain(golden_problems())
        .chain(golden_review())
        .chain(golden_setup())
        .chain(golden_facts())
        .chain(golden_diagnostics())
        .chain(golden_quick())
        .chain(golden_starters())
        .chain(golden_project_tasks())
        .chain(golden_recent())
        .chain(golden_todos())
        .chain(golden_todo_dialog())
        .chain(golden_todo_links())
        .chain(golden_todo_give())
        .chain(golden_outline())
        .chain(golden_source())
        .chain(golden_brought())
        .chain(golden_margin())
        .chain(golden_vim())
        .chain(golden_ask())
        .chain(golden_preview())
        .chain(golden_notebook())
        .chain(golden_figures())
        .chain(golden_paper())
        .chain(golden_layouts())
        .chain(golden_badge())
        .chain(restart_refused())
    {
        match msg {
            Either::Client(msg) => {
                let bytes = cellix_wire::encode(&msg).unwrap();
                assert_eq!(cellix_wire::decode::<ClientMsg>(&bytes).unwrap(), msg);
            }
            Either::Server(msg) => {
                let bytes = cellix_wire::encode(&msg).unwrap();
                assert_eq!(cellix_wire::decode::<ServerMsg>(&bytes).unwrap(), msg);
            }
        }
    }
}

/// What a newer state version might send inside a batch.
#[derive(Serialize)]
enum NewerChange {
    Fold { id: u64, lines: (u32, u32) },
}

/// A change a newer server adds reads as `Unknown` with the batch's other changes around it,
/// so the replica can ask for a snapshot rather than lose the batch unseen; a field added to a
/// known change is passed over; and a Hello from before 1.13 offers no state.
#[test]
fn a_newer_change_in_a_batch_reads_as_unknown_and_the_rest_stands() {
    use cellix_wire::state::{Change, Delta};
    let splice = rmpv::Value::Map(vec![(
        "Splice".into(),
        rmpv::Value::Map(vec![
            ("id".into(), 7.into()),
            ("from".into(), 1.into()),
            ("to".into(), 2.into()),
            ("at".into(), 0.into()),
            ("remove".into(), 0.into()),
            ("lines".into(), 1.into()),
            ("insert".into(), "a".into()),
            ("author".into(), "newer".into()),
        ]),
    )]);
    let delta = rmpv::Value::Map(vec![(
        "Delta".into(),
        rmpv::Value::Map(vec![
            ("epoch".into(), 1.into()),
            ("base".into(), 1.into()),
            ("seq".into(), 2.into()),
            ("through".into(), 0.into()),
            (
                "changes".into(),
                rmpv::Value::Array(vec![
                    value(&NewerChange::Fold {
                        id: 7,
                        lines: (1, 4),
                    }),
                    splice,
                ]),
            ),
        ]),
    )]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &delta).unwrap();
    let ServerMsg::Delta(Delta { changes, .. }) = cellix_wire::decode::<ServerMsg>(&bytes).unwrap()
    else {
        panic!("a delta");
    };
    assert!(matches!(changes[0], Change::Unknown(_)), "{changes:?}");
    assert_eq!(
        changes[1],
        Change::Splice {
            id: 7,
            from: 1,
            to: 2,
            at: 0,
            remove: 0,
            lines: 1,
            insert: "a".into(),
            by: 0,
        }
    );

    // A 1.12 Hello's caps have no state field: they read as offering none.
    let old = include_bytes!("golden/wire-1.12.bin");
    let Ok(cellix_wire::Incoming::Msg(payload)) = cellix_wire::read(&mut &old[..]) else {
        panic!("a hello");
    };
    let ClientMsg::Hello(hello) = cellix_wire::decode::<ClientMsg>(&payload).unwrap() else {
        panic!("a hello");
    };
    assert_eq!(hello.caps.state, 0);

    // A 1.22 Hello's caps don't say its window acknowledges only what it shows: they read
    // as not (1.27).
    let old = include_bytes!("golden/wire-1.22.bin");
    let Ok(cellix_wire::Incoming::Msg(payload)) = cellix_wire::read(&mut &old[..]) else {
        panic!("a hello");
    };
    let ClientMsg::Hello(hello) = cellix_wire::decode::<ClientMsg>(&payload).unwrap() else {
        panic!("a hello");
    };
    assert!(!hello.caps.acks_shown);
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
    replay(include_bytes!("golden/wire-1.12.bin"), true);
    replay(include_bytes!("golden/wire-1.13.bin"), true);
    replay(include_bytes!("golden/wire-1.16.bin"), true);
    replay(include_bytes!("golden/wire-1.21.bin"), true);
    replay(include_bytes!("golden/wire-1.30.bin"), true);
    replay(include_bytes!("golden/wire-1.31.bin"), true);
    replay(include_bytes!("golden/wire-1.32.bin"), true);
    replay(include_bytes!("golden/wire-1.33.bin"), true);
    replay(include_bytes!("golden/wire-1.34.bin"), true);
    replay(include_bytes!("golden/wire-1.35.bin"), true);
    replay(include_bytes!("golden/wire-1.36.bin"), true);
    replay(include_bytes!("golden/wire-1.37.bin"), true);
    replay(include_bytes!("golden/wire-1.38.bin"), true);
    replay(include_bytes!("golden/wire-1.39.bin"), true);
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
    let mut sent = Sent::with_budget(1 << 20);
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

/// A tab and the shell as 1.13 had them.
#[derive(Serialize, serde::Deserialize, Debug, PartialEq)]
struct OldTab {
    id: u64,
    label: String,
    path: String,
    dirty: bool,
}

#[derive(Serialize, serde::Deserialize, Debug, PartialEq)]
struct OldShell {
    revision: u64,
    tabs: Vec<OldTab>,
    active: Option<u64>,
}

/// A 1.13 window skips newer fields through 1.89's file details. A current window reads
/// a 1.13 shell with those fields at their defaults.
#[test]
fn a_shell_reads_across_1_13_and_1_16_both_ways() {
    use cellix_wire::state::{Shell, Tab};
    let new = Shell {
        memory_tip: Some("Memory short".into()),
        page_numbers: true,
        wide_pages: true,
        steady_caret: true,
        pane_left: true,
        change_waits: true,
        opens_comments: true,
        newer: Some("99.0.0".into()),
        changed_files: 7,
        waits: Some(Box::new(cellix_wire::state::Waits(
            "rust-analyzer: indexing".into(),
        ))),
        vim: false,
        preview: None,
        disabled_starters: Default::default(),
        revision: 2,
        tabs: vec![Tab {
            id: 7,
            label: "main.rs".into(),
            path: "src/main.rs".into(),
            dirty: true,
            remote: true,
            incomplete: true,
            preview: None,
            facts: Some(cellix_wire::state::Facts {
                language: "Rust".into(),
                tabs: true,
                indent: 4,
                final_newline: true,
                tracking: false,
                writing: false,
                wrap: false,
                sticky: 0,
                served: false,
                formats: false,
                map: false,
                read_only: false,
            }),
        }],
        active: Some(7),
        root: "golden".into(),
        branch: Some("main".into()),
        programs: vec![cellix_wire::state::ProgramTab {
            id: 50,
            label: "zsh".into(),
            whole: "zsh".into(),
            serial: 1,
            name: "zsh".into(),
            agent: None,
            shell: true,
            task: false,
            browser: false,
            running: false,
            exited: false,
            context: None,
            mark: None,
            acp: false,
            helper: false,
            session: None,
            was: None,
        }],
        keybindings: [(
            "Preferences: Open Settings".to_string(),
            vec!["Ctrl+Shift+8".to_string()],
        )]
        .into(),
        problems: (2, 5),
        plan: None,
        ports: None,
        problem_list: None,
        consent: None,
        start: None,
        agents: None,
        tracked: Vec::new(),
        remote: None,
        layouts: Box::new(cellix_wire::layouts::List {
            saved: vec![cellix_wire::layouts::Saved {
                name: "Review day".into(),
                ..Default::default()
            }],
            opened: 3,
            standing: None,
        }),
    };
    let old: OldShell = rmp_serde::from_slice(&rmp_serde::to_vec_named(&new).unwrap()).unwrap();
    assert_eq!(
        old,
        OldShell {
            revision: 2,
            tabs: vec![OldTab {
                id: 7,
                label: "main.rs".into(),
                path: "src/main.rs".into(),
                dirty: true,
            }],
            active: Some(7),
        }
    );
    let back: Shell = rmp_serde::from_slice(&rmp_serde::to_vec_named(&old).unwrap()).unwrap();
    assert_eq!(
        back,
        Shell {
            memory_tip: None,
            page_numbers: false,
            wide_pages: false,
            steady_caret: false,
            pane_left: false,
            change_waits: false,
            opens_comments: false,
            newer: None,
            changed_files: 0,
            waits: None,
            vim: false,
            tabs: vec![Tab {
                remote: false,
                incomplete: false,
                facts: None,
                ..new.tabs[0].clone()
            }],
            root: String::new(),
            branch: None,
            programs: Vec::new(),
            keybindings: Default::default(),
            problems: (0, 0),
            layouts: Default::default(),
            ..new
        }
    );
    // A 1.13 shell, as its golden file holds it, still encodes to the same bytes.
    let plain = Shell {
        root: String::new(),
        branch: None,
        tabs: vec![Tab {
            remote: false,
            incomplete: false,
            facts: None,
            ..back.tabs[0].clone()
        }],
        ..back
    };
    assert_eq!(
        rmp_serde::to_vec_named(&plain).unwrap(),
        rmp_serde::to_vec_named(&old).unwrap()
    );
}

#[test]
fn file_transfers_require_wire_1_24_and_round_trip() {
    const { assert!(cellix_wire::MINOR >= cellix_wire::files::SINCE) };
    let mut previous = &include_bytes!("golden/wire-1.13.bin")[..];
    let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut previous).unwrap() else {
        panic!()
    };
    let ClientMsg::Hello(hello) = cellix_wire::decode(&bytes).unwrap() else {
        panic!()
    };
    assert!(hello.minor < cellix_wire::files::SINCE);
    for msg in golden_files() {
        match msg {
            Either::Client(m) => assert_eq!(
                cellix_wire::decode::<ClientMsg>(&cellix_wire::encode(&m).unwrap()).unwrap(),
                m
            ),
            Either::Server(m) => assert_eq!(
                cellix_wire::decode::<ServerMsg>(&cellix_wire::encode(&m).unwrap()).unwrap(),
                m
            ),
        }
    }
}

fn golden_files() -> Vec<Either> {
    use cellix_wire::files::{Open, Reply, Request};
    let client = |m| Either::Client(ClientMsg::Files(m));
    let server = |m| Either::Server(ServerMsg::Files(m));
    let name = "été 1.txt".to_owned();
    vec![
        server(Reply::Open {
            action: Open::Browser,
            target: "https://example.org/".into(),
        }),
        client(Request::Upload {
            id: 7,
            name: name.clone(),
            size: 2,
        }),
        server(Reply::Written {
            id: 7,
            bytes: 0,
            to: "docs".into(),
        }),
        client(Request::Write(vec![0, 255])),
        server(Reply::Written {
            id: 7,
            bytes: 2,
            to: String::new(),
        }),
        client(Request::Commit),
        server(Reply::Uploaded {
            id: 7,
            name: name.clone(),
        }),
        server(Reply::Offer {
            id: 1,
            action: Open::Download,
            name,
        }),
        client(Request::Next { id: 1 }),
        server(Reply::Entry {
            id: 1,
            path: String::new(),
            size: Some(2),
        }),
        client(Request::Next { id: 1 }),
        server(Reply::Data {
            id: 1,
            bytes: vec![0, 255],
        }),
        client(Request::Next { id: 1 }),
        server(Reply::Done { id: 1, left_out: 2 }),
        client(Request::CancelUpload),
        client(Request::Cancel { id: 2 }),
        server(Reply::Failed {
            id: 3,
            reason: "missing".into(),
        }),
        server(Reply::UploadFailed {
            id: 7,
            reason: "full".into(),
        }),
    ]
}

/// A peer from before 1.21 reads an agent's question, a kind it doesn't know, as Unknown
/// rather than failing the summary (#127); the server sends such a peer `Permission` instead
/// (`server::for_peer`).
#[test]
fn a_question_reads_as_unknown_to_a_peer_that_doesnt_know_it() {
    #[derive(serde::Deserialize, Debug, PartialEq)]
    enum KindBefore {
        Permission,
        #[serde(other)]
        Unknown,
    }
    let bytes = cellix_wire::encode(&cellix_wire::InboxKind::Question).unwrap();
    let read: KindBefore = cellix_wire::decode(&bytes).unwrap();
    assert_eq!(read, KindBefore::Unknown);
}

/// A server before 1.33 names no minor in its start: it reads as 0, so the window doesn't
/// send it what it can't take, as `OpenFrom`. Its 1.33 start names the server's.
#[test]
fn a_start_from_before_1_33_reads_as_minor_0() {
    let starts = |mut rest: &[u8]| {
        let mut minors = Vec::new();
        // A picture's bytes come as their own frame after its head.
        while let Ok(incoming) = cellix_wire::read(&mut rest) {
            if let cellix_wire::Incoming::Msg(payload) = incoming
                && let Ok(ServerMsg::StateStart(start)) = cellix_wire::decode::<ServerMsg>(&payload)
            {
                minors.push(start.minor);
            }
        }
        minors
    };
    assert_eq!(starts(include_bytes!("golden/wire-1.32.bin")), vec![0]);
    assert_eq!(starts(include_bytes!("golden/wire-1.33.bin")), vec![33]);
    assert_eq!(starts(include_bytes!("golden/wire-1.35.bin")), vec![35]);
    assert_eq!(starts(include_bytes!("golden/wire-1.39.bin")), vec![39]);
    assert_eq!(starts(include_bytes!("golden/wire-1.40.bin")), vec![40]);
}

/// A digit pressed with Control (1.28) round-trips; a peer that reads 1.27 and older has no such
/// key in its enum, so what a client sends it is decided by `NUMBER_KEYS_SINCE`, not by it.
#[test]
fn a_numbered_tabs_key_round_trips_and_is_new_in_1_28() {
    const { assert!(cellix_wire::NUMBER_KEYS_SINCE == 28) };
    const { assert!(cellix_wire::MINOR >= cellix_wire::NUMBER_KEYS_SINCE) };
    for n in 1..=9 {
        let msg = ClientMsg::Input(cellix_wire::Input::Key {
            key: cellix_wire::Key::Number(n),
            mods: cellix_wire::Mods {
                ctrl: true,
                ..Default::default()
            },
            repeat: false,
        });
        assert_eq!(
            cellix_wire::decode::<ClientMsg>(&cellix_wire::encode(&msg).unwrap()).unwrap(),
            msg
        );
        let event = cellix_wire::key_event(
            cellix_wire::Key::Number(n),
            cellix_wire::Mods {
                ctrl: true,
                ..Default::default()
            },
        );
        assert_eq!(event.key, cellix_input::Key::Number(n));
    }
}

/// What may run on after a Stop (1.47) is a field a 1.46 window passes over, still told every name
/// a Stop is shown for; and a 1.46 server's summary, without it, reads as naming none.
#[test]
fn what_may_run_on_reads_across_1_46_and_1_47_both_ways() {
    use cellix_wire::{MayRunOn, QuitState};
    #[derive(Serialize, serde::Deserialize, Debug, PartialEq)]
    struct OldQuit {
        can_keep: bool,
        has_jobs: bool,
        dirty: bool,
        result: cellix_wire::QuitResult,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ends: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stop: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<String>,
    }
    let new = QuitState {
        can_keep: true,
        has_jobs: true,
        ends: vec!["claude-1".into(), "lead".into()],
        may_run_on: vec![MayRunOn {
            name: "lead".into(),
            starting: true,
        }],
        stop: Some("t".into()),
        ..QuitState::default()
    };
    let old: OldQuit = cellix_wire::decode(&cellix_wire::encode(&new).unwrap()).unwrap();
    assert_eq!(old.ends, ["claude-1", "lead"]);
    assert_eq!(old.stop.as_deref(), Some("t"));
    let back: QuitState = cellix_wire::decode(&cellix_wire::encode(&old).unwrap()).unwrap();
    assert_eq!(
        back,
        QuitState {
            may_run_on: Vec::new(),
            ..new
        }
    );
}

/// A `Shutdown` from a peer before 1.29 has no `end_unheld`: it reads as not asking to end what
/// can't move, which the server then stays for. And `Staying` reads as Unknown to a peer that
/// doesn't know it, though the server never sends it one.
#[test]
fn a_shutdown_from_before_1_29_never_asks_to_end_what_cant_move() {
    #[derive(Serialize)]
    enum ClientBefore {
        Shutdown { keep_sessions: bool },
    }
    let bytes = cellix_wire::encode(&ClientBefore::Shutdown {
        keep_sessions: true,
    })
    .unwrap();
    assert_eq!(
        cellix_wire::decode::<ClientMsg>(&bytes).unwrap(),
        ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        }
    );

    #[derive(serde::Deserialize, Debug, PartialEq)]
    enum ServerBefore {
        Bye {
            reason: cellix_wire::ByeReason,
        },
        #[serde(other)]
        Unknown,
    }
    let staying = ServerMsg::Staying {
        ending: vec!["the shell in Terminal 2".into()],
    };
    let bytes = cellix_wire::encode(&staying).unwrap();
    assert_eq!(
        cellix_wire::decode::<ServerBefore>(&bytes).unwrap(),
        ServerBefore::Unknown
    );
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
