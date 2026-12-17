//! What the state route's tests drive (#115): a state client with its replica, window and
//! byte counts, a frame client with its mirror, a workspace with files open, and the steps
//! that let the server and the clients take what came. Shared by every state test module.

use super::*;
pub(crate) use cellix_components::state::{Out, Problem, Replica, Window};
use cellix_render::{RegionKind, region};
pub(crate) use cellix_wire::{ClientConn, Input, Key, Mods, MouseKind};
use cellix_wire::{Display, Pipe};

pub(crate) fn hello(minor: u16, state: u16, size: (u16, u16)) -> ClientMsg {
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
pub(crate) fn core_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Core) {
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

pub(crate) fn two_files() -> (tempfile::TempDir, Core) {
    core_with(&[("notes.txt", "one\ntwo\nthree\n"), ("other.txt", "alpha\n")])
}

/// A state client: what it holds, its window and grid, and what it was told.
pub(crate) struct StateClient {
    pub(crate) conn: ClientConn,
    pub(crate) replica: Replica,
    pub(crate) window: Window,
    pub(crate) grid: Grid,
    pub(crate) frames: usize,
    pub(crate) copied: Vec<String>,
    pub(crate) problems: Vec<Problem>,
    pub(crate) said: Vec<ServerMsg>,
    /// Batches not to apply, to stand for one lost.
    pub(crate) drop_next: bool,
    /// Bytes each way as the wire frames them, plain and as a remote link sends them, each
    /// direction with its own stream.
    pub(crate) up: [usize; 2],
    pub(crate) down: [usize; 2],
    pub(crate) streams: (cellix_wire::Encoder, cellix_wire::Encoder),
}

/// The bytes a message takes on the wire: plain, and on a remote link through `stream`.
pub(crate) fn wire_bytes<T: cellix_wire::Message>(
    msg: &T,
    stream: &mut cellix_wire::Encoder,
) -> [usize; 2] {
    let mut plain = Vec::new();
    let mut remote = Vec::new();
    cellix_wire::write(&mut plain, msg, false).unwrap();
    stream.write(&mut remote, msg, true).unwrap();
    [plain.len(), remote.len()]
}

pub(crate) fn streams() -> (cellix_wire::Encoder, cellix_wire::Encoder) {
    let (mut up, mut down) = (
        cellix_wire::Encoder::default(),
        cellix_wire::Encoder::default(),
    );
    up.enable_grid_history();
    down.enable_grid_history();
    (up, down)
}

impl StateClient {
    pub(crate) fn attach(core: &mut Core, size: (u16, u16)) -> Self {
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

    pub(crate) fn send(&mut self, msg: &ClientMsg) {
        let [plain, remote] = wire_bytes(msg, &mut self.streams.0);
        self.up[0] += plain;
        self.up[1] += remote;
        self.conn.send(msg).unwrap();
    }

    pub(crate) fn out(&mut self, out: Vec<Out>) {
        for out in out {
            match out {
                Out::Send(msg) => self.send(&msg),
                Out::Clipboard(text) => self.copied.push(text),
            }
        }
    }

    /// Takes what came, as the client loop does, and draws.
    pub(crate) fn take(&mut self) {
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

    pub(crate) fn input(&mut self, input: Input) {
        let out = self.window.input(&mut self.replica, &input);
        self.out(out);
        self.window.draw(&self.replica, &mut self.grid);
    }

    pub(crate) fn key(&mut self, key: Key, ctrl: bool) {
        self.input(Input::Key {
            key,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
            repeat: false,
        });
    }

    pub(crate) fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), false);
        }
    }

    /// Presses the middle of the tab named `label`.
    pub(crate) fn press_tab(&mut self, label: &str) {
        let (x, y) = middle_of_tab(&self.grid, label);
        self.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        });
    }

    pub(crate) fn label_of_active(&self) -> Option<String> {
        let id = self.window.active()?;
        (self.replica.shell.tabs.iter())
            .find(|t| t.id == id)
            .map(|t| t.label.clone())
    }
}

/// Steps the server and lets each client take what came, a few times over, as their loops
/// would.
pub(crate) fn settle(core: &mut Core, clients: &mut [&mut StateClient]) {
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
pub(crate) fn settle_until(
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

pub(crate) fn text_of(grid: &Grid) -> String {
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
pub(crate) fn tabs_of(grid: &Grid) -> Vec<(String, bool, bool)> {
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

pub(crate) fn middle_of_tab(grid: &Grid, label: &str) -> (f32, f32) {
    let r = (grid.regions().iter())
        .find(|r| matches!(r.kind, RegionKind::Tab { .. }) && r.label.as_deref() == Some(label))
        .unwrap_or_else(|| panic!("no tab {label}: {:?}", tabs_of(grid)));
    let b = r.bounds;
    let (x, y, w, h) = (b.x as f32, b.y as f32, b.w as f32, b.h as f32);
    let unit = cellix_render::UNIT as f32;
    ((x + w / 3.0) / unit, (y + h / 2.0) / unit)
}

pub(crate) fn buffer_text(core: &Core, label: &str) -> String {
    let shell = core.app().state_shell();
    let tab = shell.tabs.iter().find(|t| t.label == label).unwrap();
    core.app().state_buffer(tab.id).unwrap().text()
}

/// What a frame client holds, from what came to it.
pub(crate) struct FrameClient {
    pub(crate) conn: ClientConn,
    pub(crate) mirror: grid::Mirror,
    pub(crate) bitmaps: ledger::Held,
    pub(crate) copied: Vec<String>,
}

impl FrameClient {
    pub(crate) fn attach(core: &mut Core, size: (u16, u16)) -> Self {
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

    pub(crate) fn take(&mut self) -> usize {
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

    pub(crate) fn settle(&mut self, core: &mut Core) {
        for _ in 0..6 {
            core.step(Instant::now());
            assert_eq!(self.take(), 0, "a frame client is sent no state");
        }
    }

    pub(crate) fn send(&mut self, core: &mut Core, input: Input) {
        self.conn.send(&ClientMsg::Input(input)).unwrap();
        self.settle(core);
    }

    pub(crate) fn key(&mut self, core: &mut Core, key: Key, ctrl: bool) {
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

    pub(crate) fn typed(&mut self, core: &mut Core, text: &str) {
        for c in text.chars() {
            self.key(core, Key::Char(c), false);
        }
    }

    pub(crate) fn press_tab(&mut self, core: &mut Core, label: &str) {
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
