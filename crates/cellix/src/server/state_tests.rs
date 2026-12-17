//! The state route (#115 step 3) through the real codec: a window that draws its own grid
//! from the workspace's data, beside frame clients, and the same actions taken on both.

use super::*;
use cellix_components::state::{Out, Problem, Replica, Window};
use cellix_render::{RegionKind, region};
use cellix_wire::{ClientConn, Display, Input, Key, Mods, MouseKind, Pipe};

fn hello(minor: u16, state: u16, size: (u16, u16)) -> ClientMsg {
    ClientMsg::Hello(Hello {
        major: cellix_wire::MAJOR,
        minor,
        version: "test".into(),
        client: ClientKind::Test,
        runtime: None,
        display: Display {
            cols: size.0,
            rows: size.1,
            ..Display::default()
        },
        caps: Caps {
            regions: true,
            state,
            ..Caps::default()
        },
    })
}

/// A workspace with two files open, `notes.txt` in front.
fn core_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    for (name, text) in files {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut app = App::new(root.clone(), (100, 30));
    for (name, _) in files.iter().rev() {
        app.open(&root.join(name)).unwrap();
    }
    (dir, Core::new(app, None))
}

fn two_files() -> (tempfile::TempDir, Core) {
    core_with(&[("notes.txt", "one\ntwo\nthree\n"), ("other.txt", "alpha\n")])
}

/// A state client: what it holds, its window and grid, and what it was told.
struct StateClient {
    conn: ClientConn,
    replica: Replica,
    window: Window,
    grid: Grid,
    frames: usize,
    copied: Vec<String>,
    problems: Vec<Problem>,
    said: Vec<ServerMsg>,
    /// Batches not to apply, to stand for one lost.
    drop_next: bool,
    /// Bytes each way as the wire frames them, plain and as a remote link sends them, each
    /// direction with its own stream.
    up: [usize; 2],
    down: [usize; 2],
    streams: (cellix_wire::Encoder, cellix_wire::Encoder),
}

/// The bytes a message takes on the wire: plain, and on a remote link through `stream`.
fn wire_bytes<T: cellix_wire::Message>(msg: &T, stream: &mut cellix_wire::Encoder) -> [usize; 2] {
    let mut plain = Vec::new();
    let mut remote = Vec::new();
    cellix_wire::write(&mut plain, msg, false).unwrap();
    stream.write(&mut remote, msg, true).unwrap();
    [plain.len(), remote.len()]
}

fn streams() -> (cellix_wire::Encoder, cellix_wire::Encoder) {
    let (mut up, mut down) = (
        cellix_wire::Encoder::default(),
        cellix_wire::Encoder::default(),
    );
    up.enable_grid_history();
    down.enable_grid_history();
    (up, down)
}

impl StateClient {
    fn attach(core: &mut Core, size: (u16, u16)) -> Self {
        let (server, mut conn) = Pipe::pair();
        conn.send(&hello(
            cellix_wire::MINOR,
            cellix_wire::state::VERSION,
            size,
        ))
        .unwrap();
        core.connect(server).unwrap();
        Self {
            conn,
            replica: Replica::default(),
            window: Window::new(size, 0),
            grid: Grid::new(1, 1, cellix_render::Style::default()),
            frames: 0,
            copied: Vec::new(),
            problems: Vec::new(),
            said: Vec::new(),
            drop_next: false,
            up: [0; 2],
            down: [0; 2],
            streams: streams(),
        }
    }

    fn send(&mut self, msg: &ClientMsg) {
        let [plain, remote] = wire_bytes(msg, &mut self.streams.0);
        self.up[0] += plain;
        self.up[1] += remote;
        self.conn.send(msg).unwrap();
    }

    fn out(&mut self, out: Vec<Out>) {
        for out in out {
            match out {
                Out::Send(msg) => self.send(&msg),
                Out::Clipboard(text) => self.copied.push(text),
            }
        }
    }

    /// Takes what came, as the client loop does, and draws.
    fn take(&mut self) {
        while let Some(msg) = self.conn.try_recv() {
            let [plain, remote] = wire_bytes(&msg, &mut self.streams.1);
            self.down[0] += plain;
            self.down[1] += remote;
            match msg {
                ServerMsg::StateStart(start) => {
                    self.replica = Replica::new(&start);
                    self.window = Window::new(self.window.size, start.epoch);
                }
                ServerMsg::Snapshot(snapshot) => {
                    let seq = snapshot.seq;
                    match self.replica.snapshot(snapshot) {
                        Ok(applied) => {
                            let out = self.window.applied(&mut self.replica, &applied);
                            self.out(out);
                            self.send(&ClientMsg::Applied { seq });
                        }
                        Err(problem) => self.problems.push(problem),
                    }
                }
                ServerMsg::Delta(delta) => {
                    if std::mem::take(&mut self.drop_next) {
                        continue;
                    }
                    match self.replica.delta(delta) {
                        Ok(Some(applied)) => {
                            let seq = applied.seq;
                            let out = self.window.applied(&mut self.replica, &applied);
                            self.out(out);
                            self.send(&ClientMsg::Applied { seq });
                        }
                        Ok(None) => {}
                        Err(problem) => {
                            let last_good = self.replica.seq;
                            self.problems.push(problem);
                            self.send(&ClientMsg::Resync(cellix_wire::state::Resync {
                                last_good,
                                ids: Vec::new(),
                            }));
                        }
                    }
                }
                ServerMsg::Reply(reply) => self.window.reply(&reply),
                ServerMsg::Frame(_) => self.frames += 1,
                other => self.said.push(other),
            }
        }
        self.window.draw(&self.replica, &mut self.grid);
    }

    fn input(&mut self, input: Input) {
        let out = self.window.input(&mut self.replica, &input);
        self.out(out);
        self.window.draw(&self.replica, &mut self.grid);
    }

    fn key(&mut self, key: Key, ctrl: bool) {
        self.input(Input::Key {
            key,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
            repeat: false,
        });
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), false);
        }
    }

    /// Presses the middle of the tab named `label`.
    fn press_tab(&mut self, label: &str) {
        let (x, y) = middle_of_tab(&self.grid, label);
        self.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        });
    }

    fn label_of_active(&self) -> Option<String> {
        let id = self.window.active()?;
        (self.replica.shell.tabs.iter())
            .find(|t| t.id == id)
            .map(|t| t.label.clone())
    }
}

/// Steps the server and lets each client take what came, a few times over, as their loops
/// would.
fn settle(core: &mut Core, clients: &mut [&mut StateClient]) {
    for _ in 0..6 {
        core.step(Instant::now());
        for client in clients.iter_mut() {
            client.take();
        }
    }
}

/// Steps the server and the clients until `done` holds, as the person waits for what they
/// asked for: work the server does in the background, as reading a large file, takes as
/// long as it takes on a loaded machine. Fails after a minute.
fn settle_until(
    core: &mut Core,
    clients: &mut [&mut StateClient],
    done: impl Fn(&[&mut StateClient]) -> bool,
) {
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while !done(clients) {
        assert!(Instant::now() < deadline, "the workspace never got there");
        settle(core, clients);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn text_of(grid: &Grid) -> String {
    (0..grid.height())
        .map(|y| {
            (0..grid.width())
                .map(|x| grid.cell(x, y).symbol.as_str().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The tabs a grid's regions name, with whether each is in front and has unsaved edits.
fn tabs_of(grid: &Grid) -> Vec<(String, bool, bool)> {
    (grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .filter_map(|r| {
            Some((
                r.label.clone()?,
                r.state & region::SELECTED != 0,
                r.state & region::DIRTY != 0,
            ))
        })
        .collect()
}

fn middle_of_tab(grid: &Grid, label: &str) -> (f32, f32) {
    let r = (grid.regions().iter())
        .find(|r| matches!(r.kind, RegionKind::Tab { .. }) && r.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no tab {label}: {:?}", tabs_of(grid)));
    let b = r.bounds;
    let (x, y, w, h) = (b.x as f32, b.y as f32, b.w as f32, b.h as f32);
    let unit = cellix_render::UNIT as f32;
    ((x + w / 3.0) / unit, (y + h / 2.0) / unit)
}

fn buffer_text(core: &Core, label: &str) -> String {
    let shell = core.app().state_shell();
    let tab = shell.tabs.iter().find(|t| t.label == label).unwrap();
    core.app().state_buffer(tab.id).unwrap().text()
}

/// A client that offers state is sent the workspace's data and draws it itself: the file's
/// lines and the tabs are in its own grid, a typed letter shows there before the server has
/// answered, and in all of it the server draws no grid and sends no frame.
#[test]
fn a_state_client_is_sent_data_and_no_grid_is_drawn_for_it() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    assert!(client.replica.started(), "{:?}", client.said);
    assert_eq!(client.frames, 0);
    let text = text_of(&client.grid);
    assert!(
        text.contains("notes.txt") && text.contains("other.txt"),
        "{text}"
    );
    assert!(text.contains("one") && text.contains("three"), "{text}");
    client.typed("ab");
    assert!(
        text_of(&client.grid).contains("abone"),
        "shown before any answer"
    );
    settle(&mut core, &mut [&mut client]);
    assert_eq!(buffer_text(&core, "notes.txt"), "abone\ntwo\nthree\n");
    assert_eq!(client.window.pending(), 0);
    assert!(text_of(&client.grid).contains("abone"));
    assert!(
        tabs_of(&client.grid).contains(&("notes.txt".to_string(), true, true)),
        "in front, and unsaved: {:?}",
        tabs_of(&client.grid)
    );
    assert_eq!(core.grid_draws(), 0, "no grid drawn for a state client");
    assert_eq!(client.frames, 0);
    assert!(client.problems.is_empty(), "{:?}", client.problems);
    // Idle: nothing more goes out.
    let before = client.replica.seq;
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.replica.seq, before, "an idle view is sent nothing");
}

/// What a frame client holds, from what came to it.
struct FrameClient {
    conn: ClientConn,
    mirror: grid::Mirror,
    bitmaps: ledger::Held,
    copied: Vec<String>,
}

impl FrameClient {
    fn attach(core: &mut Core, size: (u16, u16)) -> Self {
        let (server, mut conn) = Pipe::pair();
        conn.send(&hello(cellix_wire::MINOR, 0, size)).unwrap();
        core.connect(server).unwrap();
        Self {
            conn,
            mirror: grid::Mirror::new(),
            bitmaps: ledger::Held::new(),
            copied: Vec::new(),
        }
    }

    fn take(&mut self) -> usize {
        let mut states = 0;
        while let Some(msg) = self.conn.try_recv() {
            match msg {
                ServerMsg::Frame(frame) => {
                    let seq = self.mirror.apply(frame, &self.bitmaps).unwrap();
                    self.conn.send(&ClientMsg::Ack { seq }).unwrap();
                }
                ServerMsg::Bitmap(head) => self.bitmaps.take(head).unwrap(),
                ServerMsg::ForgetBitmaps(ids) => self.bitmaps.forget(&ids),
                ServerMsg::Clipboard(text) => self.copied.push(text),
                ServerMsg::StateStart(_) | ServerMsg::Snapshot(_) | ServerMsg::Delta(_) => {
                    states += 1
                }
                _ => {}
            }
        }
        states
    }

    fn settle(&mut self, core: &mut Core) {
        for _ in 0..6 {
            core.step(Instant::now());
            assert_eq!(self.take(), 0, "a frame client is sent no state");
        }
    }

    fn send(&mut self, core: &mut Core, input: Input) {
        self.conn.send(&ClientMsg::Input(input)).unwrap();
        self.settle(core);
    }

    fn key(&mut self, core: &mut Core, key: Key, ctrl: bool) {
        let mods = Mods {
            ctrl,
            ..Mods::default()
        };
        self.send(
            core,
            Input::Key {
                key,
                mods,
                repeat: false,
            },
        );
    }

    fn typed(&mut self, core: &mut Core, text: &str) {
        for c in text.chars() {
            self.key(core, Key::Char(c), false);
        }
    }

    fn press_tab(&mut self, core: &mut Core, label: &str) {
        let (x, y) = middle_of_tab(self.mirror.grid(), label);
        let press = |kind| Input::Mouse {
            kind,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        };
        self.send(core, press(MouseKind::Left));
        self.send(core, press(MouseKind::Up));
    }
}

/// The same scripted actions taken on a frame client and on a state client, each against a
/// workspace of its own, leave the same files on disk and in the buffers, press the same
/// tabs, copy the same text and show the same tab facts; the frame route drew grids and the
/// state route none.
#[test]
fn the_same_actions_on_frames_and_on_state_leave_the_same_workspace() {
    let (frame_dir, mut frame_core) = two_files();
    let (state_dir, mut state_core) = two_files();
    let mut frame = FrameClient::attach(&mut frame_core, (100, 30));
    frame.settle(&mut frame_core);
    let mut state = StateClient::attach(&mut state_core, (100, 30));
    settle(&mut state_core, &mut [&mut state]);

    let facts = |frame: &FrameClient, state: &StateClient| {
        let mut f = tabs_of(frame.mirror.grid());
        let mut s = tabs_of(&state.grid);
        f.sort();
        s.sort();
        (f, s)
    };
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "the same tabs, in front and unsaved alike");

    // A press on the other file's tab, then typing and saving there.
    frame.press_tab(&mut frame_core, "other.txt");
    state.press_tab("other.txt");
    settle(&mut state_core, &mut [&mut state]);
    assert_eq!(state.label_of_active().as_deref(), Some("other.txt"));
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "the press picked the same tab");
    frame.typed(&mut frame_core, "be");
    state.typed("be");
    settle(&mut state_core, &mut [&mut state]);
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "both unsaved");
    frame.key(&mut frame_core, Key::Char('s'), true);
    state.key(Key::Char('s'), true);
    settle(&mut state_core, &mut [&mut state]);

    // Back to the notes, a new line put in at the top, and everything copied. The frame
    // route offers words while typing, which the state window doesn't yet (#115 step 4):
    // Escape closes the offer there and does nothing here.
    frame.press_tab(&mut frame_core, "notes.txt");
    state.press_tab("notes.txt");
    settle(&mut state_core, &mut [&mut state]);
    for (key, ctrl) in [(Key::Enter, false), (Key::Up, false)] {
        frame.key(&mut frame_core, key, ctrl);
        state.key(key, ctrl);
    }
    frame.typed(&mut frame_core, "top");
    frame.key(&mut frame_core, Key::Esc, false);
    state.typed("top");
    state.key(Key::Esc, false);
    frame.key(&mut frame_core, Key::Char('a'), true);
    frame.key(&mut frame_core, Key::Char('c'), true);
    state.key(Key::Char('a'), true);
    state.key(Key::Char('c'), true);
    settle(&mut state_core, &mut [&mut state]);

    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s);
    assert_eq!(frame.copied, state.copied, "the same text copied");
    assert_eq!(state.copied, ["top\none\ntwo\nthree\n"]);
    for name in ["notes.txt", "other.txt"] {
        assert_eq!(
            std::fs::read_to_string(frame_dir.path().join(name)).unwrap(),
            std::fs::read_to_string(state_dir.path().join(name)).unwrap(),
            "{name} on disk"
        );
        assert_eq!(
            buffer_text(&frame_core, name),
            buffer_text(&state_core, name),
            "{name} in the workspace"
        );
    }
    assert_eq!(
        std::fs::read_to_string(state_dir.path().join("other.txt")).unwrap(),
        "bealpha\n"
    );
    assert!(frame_core.grid_draws() > 0);
    assert_eq!(state_core.grid_draws(), 0);
    assert!(state.problems.is_empty(), "{:?}", state.problems);
}

/// Two state windows on one workspace each watch their own document: an edit to one is sent
/// as text only to the window watching it, and as a tab's unsaved mark to both.
#[test]
fn each_window_is_sent_only_what_it_watches() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (60, 12));
    let mut b = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut a, &mut b]);
    b.press_tab("other.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.replica.doc(a.window.active().unwrap()).is_none(),
        "b let go of notes"
    );
    a.typed("x");
    settle(&mut core, &mut [&mut a, &mut b]);
    let notes = a.window.active().unwrap();
    assert_eq!(a.replica.doc(notes).unwrap().line(0), Some("xone"));
    assert!(b.replica.doc(notes).is_none(), "b is sent no text of notes");
    assert_eq!(
        tabs_of(&b.grid),
        [
            ("other.txt".to_string(), true, false),
            ("notes.txt".to_string(), false, true)
        ]
    );
    assert!(text_of(&b.grid).contains("alpha"));
    assert_eq!(core.grid_draws(), 0);
}

/// A lost batch is a gap: the window asks again, is sent a snapshot, and holds what the
/// workspace holds.
#[test]
fn a_lost_batch_is_repaired_by_a_snapshot() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    client.typed("a");
    client.drop_next = true;
    settle(&mut core, &mut [&mut client]);
    client.typed("b");
    settle(&mut core, &mut [&mut client]);
    assert!(
        matches!(client.problems.first(), Some(Problem::Gap { .. })),
        "{:?}",
        client.problems
    );
    let notes = client.window.active().unwrap();
    assert_eq!(
        client.replica.doc(notes).unwrap().line(0),
        Some("abone"),
        "repaired"
    );
    assert_eq!(buffer_text(&core, "notes.txt"), "abone\ntwo\nthree\n");
    assert_eq!(client.window.pending(), 0);
}

/// A client of 1.12 or one that doesn't offer state is sent frames as before, beside a state
/// client on the same workspace.
#[test]
fn an_older_or_plain_client_gets_frames_beside_a_state_client() {
    let (_dir, mut core) = two_files();
    let mut state = StateClient::attach(&mut core, (60, 12));
    let mut clients = Vec::new();
    for (minor, offer) in [(12, cellix_wire::state::VERSION), (cellix_wire::MINOR, 0)] {
        let (server, mut conn) = Pipe::pair();
        conn.send(&hello(minor, offer, (60, 12))).unwrap();
        core.connect(server).unwrap();
        clients.push(FrameClient {
            conn,
            mirror: grid::Mirror::new(),
            bitmaps: ledger::Held::new(),
            copied: Vec::new(),
        });
    }
    for _ in 0..4 {
        core.step(Instant::now());
        state.take();
        for client in &mut clients {
            assert_eq!(client.take(), 0);
        }
    }
    for client in &clients {
        assert!(text_of(client.mirror.grid()).contains("notes.txt"));
    }
    assert_eq!(core.state_clients(), 1);
    assert_eq!(state.frames, 0);
}

/// A window that goes and comes back starts again from a new epoch's snapshot, with what
/// was done meanwhile.
#[test]
fn a_window_that_comes_back_starts_from_a_new_snapshot() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    let first = client.replica.epoch;
    drop(client);
    core.step(Instant::now());
    assert_eq!(core.clients(), 0);
    let notes = core.app().state_shell().active.unwrap();
    core.app_mut()
        .state_edit(notes, 0, 0, "meanwhile ")
        .unwrap();
    let mut again = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut again]);
    assert_ne!(again.replica.epoch, first);
    assert!(text_of(&again.grid).contains("meanwhile one"));
}

/// A frame window and a state window type at once into one file, the state window's letters
/// composed against text that hasn't the other's yet: both land where each was typed, and
/// the state window ends holding what the workspace holds.
#[test]
fn two_writers_far_apart_both_land() {
    let (_dir, mut core) = two_files();
    let mut frame = FrameClient::attach(&mut core, (100, 30));
    let mut state = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut state]);
    frame.take();
    // The state window's caret to the end of "three".
    state.key(Key::Down, false);
    state.key(Key::Down, false);
    state.key(Key::End, false);
    // Both type before either hears of the other.
    frame
        .conn
        .send(&ClientMsg::Input(Input::Text("AB".into())))
        .unwrap();
    state.typed("!");
    settle(&mut core, &mut [&mut state]);
    let notes = state.window.active().unwrap();
    assert_eq!(buffer_text(&core, "notes.txt"), "ABone\ntwo\nthree!\n");
    let doc = state.replica.doc(notes).unwrap();
    assert_eq!(
        (0..3).map(|n| doc.line(n).unwrap()).collect::<Vec<_>>(),
        ["ABone", "two", "three!"]
    );
    assert_eq!(state.window.pending(), 0);
    assert!(state.problems.is_empty(), "{:?}", state.problems);
}

/// An edit that overlaps another's, sent against an older revision, is refused as a
/// conflict, and the window shows what the workspace kept.
#[test]
fn an_overlapping_edit_is_a_conflict() {
    let (_dir, mut core) = two_files();
    let mut state = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut state]);
    let notes = state.window.active().unwrap();
    // Someone else replaces "one" before this window's delete of its "o" arrives.
    core.app_mut().state_edit(notes, 0, 3, "ONE").unwrap();
    state.key(Key::Delete, false);
    settle(&mut core, &mut [&mut state]);
    assert_eq!(buffer_text(&core, "notes.txt"), "ONE\ntwo\nthree\n");
    assert_eq!(state.replica.doc(notes).unwrap().line(0), Some("ONE"));
    assert_eq!(state.window.pending(), 0);
}

/// Scrolling a long file asks for the lines coming into view, a screen at a time, and the
/// window keeps only about three screens of it.
#[test]
fn scrolling_asks_for_lines_and_keeps_few() {
    let long: String = (0..2000).map(|n| format!("line {n:04}\n")).collect();
    let (_dir, mut core) = core_with(&[("long.txt", &long)]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    for _ in 0..200 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 1,
            x: 10.0,
            y: 5.0,
            mods: Mods::default(),
        });
        settle(&mut core, &mut [&mut client]);
    }
    let text = text_of(&client.grid);
    assert!(text.contains("line 0600"), "{text}");
    assert!(!text.contains('…'), "every line in view is held: {text}");
    let doc = client.replica.doc(client.window.active().unwrap()).unwrap();
    assert!(
        doc.held_bytes() <= 40 * 10,
        "{} bytes held",
        doc.held_bytes()
    );
    assert_eq!(core.grid_draws(), 0);
}

/// The trace's typing and wheel cases on the state route (docs/plans/client-drawing.md §1):
/// the 10.4 MB file of 160,000 lines in a 113 × 29 window, ten letters and ten notches, with
/// the bytes both ways as the wire frames them, plain and deflated as on a remote link, and
/// how long each takes to show in the window's own grid. Printed for the step's report; the
/// bounds only keep it from growing unseen.
#[test]
fn the_trace_on_the_state_route() {
    let big: String = (0..160_000)
        .map(|i: u64| {
            format!(
                "LINEROW{i:06} sample {:016} abcdefghijklmnopqrstuvwxyz\n",
                i * i
            )
        })
        .collect();
    assert_eq!(big.len(), 10_400_000);
    let (_dir, mut core) = core_with(&[("book.txt", &big)]);
    let mut client = StateClient::attach(&mut core, (113, 29));
    // The file is read in the background, its first part first.
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("LINEROW000000")
    });
    let opened = (client.up, client.down);
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let p95 = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[(v.len() * 95).div_ceil(100) - 1]
    };
    let mut key_bytes = [Vec::new(), Vec::new()];
    let mut key_ms = Vec::new();
    for c in "QWERTYUIOP".chars() {
        let before = (client.up, client.down);
        let start = Instant::now();
        client.key(Key::Char(c), false);
        key_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        let shown = text_of(&client.grid);
        assert!(
            shown.contains(&format!("{c}LINEROW000000")),
            "{shown}\n{:?} {:?}",
            client.problems,
            client.said
        );
        settle(&mut core, &mut [&mut client]);
        for (link, bytes) in key_bytes.iter_mut().enumerate() {
            bytes.push(
                (client.up[link] - before.0[link] + client.down[link] - before.1[link]) as f64,
            );
        }
    }
    let before = (client.up, client.down);
    let mut notch_ms = Vec::new();
    for _ in 0..10 {
        let start = Instant::now();
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 1,
            x: 67.0,
            y: 13.0,
            mods: Mods::default(),
        });
        notch_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        settle(&mut core, &mut [&mut client]);
    }
    let notch: Vec<f64> = (0..2)
        .map(|link| {
            (client.up[link] - before.0[link] + client.down[link] - before.1[link]) as f64 / 10.0
        })
        .collect();
    let shown = text_of(&client.grid);
    assert!(shown.contains("LINEROW000030"), "{shown}");
    let rows: Vec<&str> = shown.lines().collect();
    let text_rows = &rows[1..rows.len() - 1];
    assert!(
        text_rows.iter().all(|row| !row.contains('…')),
        "every line in view is held: {shown}"
    );
    eprintln!(
        "state trace: open {}+{} B plain, {}+{} B remote; key median {} B plain, {} B remote; \
         notch {:.0} B plain, {:.0} B remote amortized; local echo p95 {:.3} ms, notch p95 \
         {:.3} ms (this build); grid draws {}",
        opened.0[0],
        opened.1[0],
        opened.0[1],
        opened.1[1],
        median(key_bytes[0].clone()),
        median(key_bytes[1].clone()),
        notch[0],
        notch[1],
        p95(key_ms),
        p95(notch_ms),
        core.grid_draws()
    );
    assert_eq!(core.grid_draws(), 0);
    assert!(median(key_bytes[0].clone()) < 400.0);
    assert!(
        median(key_bytes[1].clone()) <= 100.0,
        "the plan's target per letter"
    );
    assert!(notch[1] <= 120.0, "the plan's target per notch");
    assert!(
        opened.1[1] < 12 * 1024,
        "opening sends a screen, not the file"
    );
}
