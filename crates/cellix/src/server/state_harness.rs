//! What the state route's tests drive (#115): a state client with its replica, window and
//! byte counts, a frame client with its mirror, a workspace with files open, and the steps
//! that let the server and the clients take what came. Shared by every state test module.

use super::*;
pub(crate) use cellix_components::state::{Client, Out, Problem};
use cellix_render::{CellMeasure, RegionKind, region};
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
            // It acknowledges a frame as it takes it, which for a test is as it shows it.
            acks_shown: true,
            list_answers: false,
            ..Caps::default()
        },
    })
}

/// A workspace with two files open, `notes.txt` in front.
pub(crate) fn core_with(files: &[(&str, &str)]) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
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
    /// Its replica, window and the problems it met, as every client's state route holds them.
    pub(crate) state: Client,
    /// Kept from draw to draw, as every client keeps its own.
    pub(crate) measure: std::rc::Rc<dyn cellix_render::Measure>,
    pub(crate) grid: Grid,
    pub(crate) frames: usize,
    pub(crate) copied: Vec<String>,
    pub(crate) said: Vec<ServerMsg>,
    /// Batches not to apply, to stand for one lost.
    pub(crate) drop_next: bool,
    /// Draw into the back buffer without presenting it to the person.
    pub(crate) hold_picture: bool,
    /// Bytes each way as the wire frames them, plain and as a remote link sends them, each
    /// direction with its own stream.
    pub(crate) up: [usize; 2],
    pub(crate) down: [usize; 2],
    /// The longest message that came, as the wire frames it plain.
    pub(crate) largest: usize,
    pub(crate) streams: (cellix_wire::Encoder, cellix_wire::Encoder),
    /// Program lines sent to it, over every batch (1.30).
    pub(crate) program_lines: usize,
    /// The replies that came, as sent.
    pub(crate) replies: Vec<cellix_wire::state::Reply>,
    pub(crate) outlines: Vec<cellix_wire::state::OutlineList>,
    pub(crate) answers: Vec<cellix_wire::ask::Answer>,
    pub(crate) todo_patches: Vec<cellix_wire::review::todos::Patch>,
    pub(crate) recent_lists: Vec<cellix_wire::state::RecentList>,
    pub(crate) quick_lists: Vec<cellix_wire::state::QuickList>,
    /// Lines whose colours came, over every batch (1.31).
    pub(crate) colour_lines: usize,
    /// The changes to the comments that came, in order, and the bytes of each batch that
    /// held one, as the wire frames it plain (1.64).
    pub(crate) picture_reads: Vec<u64>,
    pub(crate) comment_changes: Vec<(cellix_wire::comments::Changed, usize)>,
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

pub(crate) fn press_word(client: &mut StateClient, word: &str) {
    let (x, y) = (0..client.grid.height())
        .find_map(|y| {
            let row = client.grid.row_text(y);
            row.find(word).map(|i| (row[..i].chars().count(), y))
        })
        .unwrap_or_else(|| panic!("missing {word} in {}", client.grid.text()));
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
}

impl StateClient {
    pub(crate) fn attach(core: &mut Core, size: (u16, u16)) -> Self {
        Self::attach_at(core, size, cellix_wire::MINOR)
    }

    /// A window that says it speaks `minor`, to see what an older peer is sent.
    pub(crate) fn attach_at(core: &mut Core, size: (u16, u16), minor: u16) -> Self {
        Self::attach_with_cell(core, size, minor, None)
    }

    /// A window that says it speaks `minor` and, given a `cell` of device pixels, draws
    /// pictures as a terminal with Kitty's graphics does.
    pub(crate) fn attach_with_cell(
        core: &mut Core,
        size: (u16, u16),
        minor: u16,
        cell: Option<(u16, u16)>,
    ) -> Self {
        let (server, mut conn) = Pipe::pair();
        let mut said = hello(minor, cellix_wire::state::VERSION, size);
        if let ClientMsg::Hello(hello) = &mut said
            && cell.is_some()
        {
            hello.display.cell = cell;
            hello.display.tier = cellix_wire::Tier::Direct;
        }
        conn.send(&said).unwrap();
        core.connect(server).unwrap();
        let mut client = Self::over(conn, size);
        client
            .state
            .window
            .display_cell(cell.map(|(w, h)| (w.into(), h.into())), 1.0);
        client
    }

    /// The window at `conn`, which has said hello.
    pub(crate) fn over(conn: ClientConn, size: (u16, u16)) -> Self {
        Self {
            conn,
            state: Client::new(size)
                .with_card_markdown(&crate::card_page::Pages)
                .with_documents(&crate::held_page::HeldPages),
            measure: std::rc::Rc::new(CellMeasure),
            grid: Grid::new(1, 1, cellix_render::Style::default()),
            frames: 0,
            copied: Vec::new(),
            said: Vec::new(),
            drop_next: false,
            hold_picture: false,
            up: [0; 2],
            down: [0; 2],
            largest: 0,
            streams: streams(),
            program_lines: 0,
            replies: Vec::new(),
            outlines: Vec::new(),
            answers: Vec::new(),
            todo_patches: Vec::new(),
            recent_lists: Vec::new(),
            quick_lists: Vec::new(),
            colour_lines: 0,
            picture_reads: Vec::new(),
            comment_changes: Vec::new(),
        }
    }

    /// Puts the window's side pane away, as Ctrl+J does, letting go of the program it
    /// watched, for a test that watches programs by hand. Before a program is listed, none
    /// brings it back, and none is sized to it.
    pub(crate) fn side_away(&mut self) {
        assert!(self.state.started(), "a window to put it away in");
        self.state.window.side.put_away();
        let out = self.state.window.watch(&mut self.state.replica);
        self.out(out);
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
                Out::CommentPicture(n) => self.picture_reads.push(n),
            }
        }
    }

    /// Takes what came, as the client loop does, and draws.
    pub(crate) fn take(&mut self) {
        while let Some(msg) = self.conn.try_recv() {
            let [plain, remote] = wire_bytes(&msg, &mut self.streams.1);
            self.down[0] += plain;
            self.down[1] += remote;
            self.largest = self.largest.max(plain);
            if matches!(msg, ServerMsg::Delta(_)) && std::mem::take(&mut self.drop_next) {
                continue;
            }
            self.program_lines += program_lines(&msg);
            // What the workspace copied for this window, such as a file's path.
            if let ServerMsg::Clipboard(text) = &msg {
                self.copied.push(text.clone());
            }
            if let ServerMsg::Delta(delta) = &msg {
                self.colour_lines += (delta.changes.iter())
                    .map(|c| match c {
                        cellix_wire::state::Change::Colours { lines, .. } => lines.len(),
                        _ => 0,
                    })
                    .sum::<usize>();
                for change in &delta.changes {
                    if let cellix_wire::state::Change::Ask(answer) = change {
                        self.answers.push(answer.clone());
                    }
                    if let cellix_wire::state::Change::Outline(list) = change {
                        self.outlines.push(list.clone());
                    }
                    if let cellix_wire::state::Change::Todos(patch) = change {
                        self.todo_patches.push(patch.clone());
                    }
                    if let cellix_wire::state::Change::Recent(list) = change {
                        self.recent_lists.push(list.clone());
                    }
                    if let cellix_wire::state::Change::QuickList(list) = change {
                        self.quick_lists.push(list.clone());
                    }
                    if let cellix_wire::state::Change::Comments(change) = change {
                        self.comment_changes.push(((**change).clone(), plain));
                    }
                }
            }
            if let ServerMsg::Reply(reply) = &msg {
                self.replies.push(reply.clone());
            }
            match msg {
                msg if Client::wants(&msg) => {
                    let out = self.state.take(msg);
                    self.out(out);
                }
                ServerMsg::Frame(_) => self.frames += 1,
                other => self.said.push(other),
            }
        }
        self.draw();
    }

    /// Draws the window and puts it on the screen, as a client does, for a person who reads
    /// a question before answering it: what it shows first stood there the 300 ms a button
    /// that can't be taken back waits for (`QUESTION_WAIT`), as a unit test's `App` doesn't
    /// wait unless it's armed.
    pub(crate) fn draw(&mut self) {
        self.state.draw(&mut self.grid, &self.measure);
        if self.hold_picture {
            return;
        }
        let read = cellix_components::state::window::QUESTION_WAIT;
        let now = Instant::now();
        self.state
            .presented_at(now.checked_sub(read).unwrap_or(now));
        if let Some(msg) = self.state.window.watch_figures() {
            self.send(&msg);
        }
        let out = self.state.rested(now);
        self.out(out);
    }

    pub(crate) fn input(&mut self, input: Input) {
        let out = self.state.input(&input, &CellMeasure);
        self.out(out);
        self.draw();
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
        let id = self.state.window.active()?;
        (self.state.replica.shell.tabs.iter())
            .find(|t| t.id == id)
            .map(|t| t.label.clone())
    }
}

/// Program lines a message carries.
fn program_lines(msg: &ServerMsg) -> usize {
    use cellix_wire::state::{Change, Object};
    match msg {
        ServerMsg::Snapshot(s) => (s.objects.iter())
            .map(|o| match o {
                Object::Program { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum(),
        ServerMsg::Delta(d) => (d.changes.iter())
            .map(|c| match c {
                Change::Lines { lines, .. } => lines.len(),
                _ => 0,
            })
            .sum(),
        _ => 0,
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

/// Settles until nothing more has gone either way for a while, so what background work sends
/// late, as a file's history, isn't counted with what comes next.
pub(crate) fn settle_quiet(core: &mut Core, client: &mut StateClient) {
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    let mut last = (client.up, client.down);
    let mut since = Instant::now();
    while since.elapsed() < std::time::Duration::from_millis(400) {
        assert!(Instant::now() < deadline, "never quiet");
        settle(core, &mut [client]);
        client.draw();
        if last != (client.up, client.down) {
            (last, since) = ((client.up, client.down), Instant::now());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Steps the server and the clients until `done` holds, as the person waits for what they
/// asked for: work the server does in the background, as reading a large file, takes as
/// long as it takes on a loaded machine. Fails after a minute.
#[track_caller]
pub(crate) fn settle_until(
    core: &mut Core,
    clients: &mut [&mut StateClient],
    done: impl Fn(&[&mut StateClient]) -> bool,
) {
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while !done(clients) {
        if Instant::now() >= deadline {
            let screens: Vec<String> = clients.iter().map(|c| c.grid.text()).collect();
            panic!(
                "the workspace never got there:\n{}",
                screens.join("\n---\n")
            );
        }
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

/// Whether this run's App tests go through the state route: `CELLIX_APP_ROUTE=state`, as
/// `harness/x test-state` runs them (#115 step 5).
fn route_from_env() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("CELLIX_APP_ROUTE").as_deref() == Ok("state"))
}

/// An App's way to the person in a test: drawn by itself, as on the frame route, or through
/// the workspace server's state route and a state client's window. On the state route an App
/// test's draws are the window's grid and its presses are the window's input, so the same
/// assertions read what a state window shows and changes.
///
/// What crosses between the App and the window here, and nothing more, since each crossing is
/// one a real state client doesn't have and a test could pass on it while the product fails
/// (#134); add to it only with the lead's yes:
/// - Quit is the terminal client's own command. It goes through the connection before
///   the server asks about the last window's unsaved work (#448).
/// - A test's `app.run(command)` is done by the window (`Window::command`), as a person's key
///   or palette pick is, and one the window has no way to do fails the test: that's the gap.
///   What the App runs itself, as it handles the server's actions or an agent's tools, is the
///   server's work and stays on the App (`App::run_here`).
/// - `app.selected_text()` reads the window's selection as the window holds it after the last
///   event, never worked out again here. It's for reading: the App never takes it, so nothing
///   it does next acts on it, as in a state window.
/// - What the window copies lands in the App's `outgoing_clipboard`, where a test reads a copy,
///   as a terminal client hands the window's clipboard to the terminal.
#[derive(Default)]
pub(crate) struct RouteCell {
    on: bool,
    pub(crate) hold_picture: bool,
    /// The route is taking a turn: what the App does meanwhile is the server's own.
    busy: std::cell::Cell<bool>,
    /// The App is polling, which is the server's own work too.
    pub(crate) polling: std::cell::Cell<bool>,
    route: std::cell::RefCell<Option<Box<Route>>>,
}

impl RouteCell {
    pub(crate) fn comment_question(&self) -> Option<cellix_wire::state::Question> {
        self.route
            .borrow()
            .as_ref()?
            .client
            .replica
            .comments
            .as_ref()?
            .checks
            .deleting
            .clone()
    }

    pub(crate) fn present_picture(&mut self) {
        self.hold_picture = false;
        if let Some(route) = self.route.get_mut() {
            route.client.presented();
        }
    }

    /// Observe the pane actually used by an App test. None on the frame route.
    pub(crate) fn window<T>(
        &self,
        read: impl FnOnce(&cellix_components::state::Window) -> T,
    ) -> Option<T> {
        if !self.on {
            return None;
        }
        self.route.borrow().as_ref().map(|r| read(&r.client.window))
    }

    /// Where the window's side pane stands, its divider and tab row included: None while the App is at the
    /// server's own work, on the frame route, or before the window has drawn.
    pub(crate) fn pane_area(&self) -> Option<Option<cellix_render::Rect>> {
        if !self.on || self.busy.get() || self.polling.get() {
            return None;
        }
        let route = self.route.try_borrow().ok()?;
        let side = route.as_ref()?.client.window.layout().side;
        // Beside the file its first column is the divider's, as the frame route counts it.
        Some(side.map(|side| {
            let x = match side.under {
                true => side.tabs.x,
                false => side.tabs.x.min(side.divider.x),
            };
            cellix_render::Rect {
                x,
                w: side.tabs.right() - x,
                h: side.body.bottom() - side.tabs.y,
                ..side.tabs
            }
        }))
    }

    pub(crate) fn quick_walk(&self) -> Option<(bool, usize)> {
        self.route.borrow().as_ref()?.link.quick_walk()
    }

    pub(crate) fn enabled(&self) -> bool {
        self.on
    }

    /// Test setup for a selection on a document already opened by the App.
    /// A frame editor's own selections are never read by the state client.
    pub(crate) fn select_in_file(&mut self, file: u64, start: (u32, usize), end: (u32, usize)) {
        let route = self
            .route
            .get_mut()
            .as_mut()
            .expect("draw the state window first");
        let window = &mut route.client.window;
        assert_eq!(window.file(), Some(file), "select in the file on screen");
        let pane = &mut window.panes[window.focus];
        pane.place(start, false);
        pane.place(end, true);
        pane.show_caret();
    }

    /// Test setup when a program is started directly by the App rather than this client.
    pub(crate) fn focus_program(&mut self) {
        if let Some(route) = self.route.get_mut() {
            let window = &mut route.client.window;
            window.side.active = Some(
                route
                    .client
                    .replica
                    .shell
                    .programs
                    .first()
                    .expect("started program")
                    .id,
            );
            window.side.bring();
        }
    }

    /// Takes back what the window's foot says, as `app.say("")` does on the frame route.
    pub(crate) fn unsay(&mut self) {
        if let Some(r) = self.route.get_mut() {
            r.client.window.said = None;
        }
    }

    pub(crate) fn set_pane_width(&mut self, columns: u16) {
        if self.on
            && let Some(r) = self.route.get_mut()
        {
            r.client.window.side.width = Some(columns);
        }
    }

    pub(crate) fn from_env() -> Self {
        Self {
            on: route_from_env(),
            ..Self::default()
        }
    }

    /// Puts this App on the state route, or back on frames, whatever the run's mode.
    pub(crate) fn set(&mut self, on: bool) {
        self.on = on;
        *self.route.get_mut() = None;
    }
}

/// Draws `app` into `grid` through the state route, if it's on: what was owed goes across
/// and the state client's window draws. Says whether it did.
pub(crate) fn draw(app: &App, grid: &mut Grid) -> bool {
    let cell = &app.route;
    if !cell.on || cell.busy.get() {
        return false;
    }
    cell.busy.set(true);
    let mut slot = cell.route.borrow_mut();
    let route = slot.get_or_insert_with(|| Box::new(Route::new(app)));
    // A view can change size without a terminal resize event, for example
    // when the parent workspace resizes it or a test switches views.
    let out = route.client.resize_display(
        app.size(),
        app.measure()
            .cell_pixels()
            .filter(|_| !app.measure().in_cells()),
        app.measure().row_air(),
    );
    route.out(out);
    route.settle(app);
    route.draw(app, grid);
    // Only the test's visible grid presents the question. The scratch
    // draws before an input cannot arm an unseen confirmation.
    if !cell.hold_picture && grid.width() >= app.size().0 && grid.height() >= app.size().1 {
        // As long ago as a test with no wait of its own takes it to have been read, for a plan's
        // buttons too, which count from here.
        let (now, arm) = app.press_clock();
        let read = cellix_components::state::window::QUESTION_WAIT.saturating_sub(arm);
        route
            .client
            .presented_at(now.checked_sub(read).unwrap_or(now));
        if let Some(msg) = route.client.window.watch_figures() {
            route.conn.send(&msg).unwrap();
        }
        let out = route.client.rested(Instant::now());
        route.out(out);
    }
    cell.busy.set(false);
    true
}

/// A test's `app.run(command)` on the state route: the window does it as a person's key or
/// palette pick does it there, and a command it has no way to run fails the test, as the gap
/// it is. Gives the command back where the route is off, or busy with the server's own turn,
/// for the App to run itself (#134).
pub(crate) fn run(app: &mut App, command: Command) -> Option<Command> {
    if !app.route.on || app.route.busy.get() {
        return Some(command);
    }
    app.route.busy.set(true);
    let mut route = (app.route.route.get_mut().take()).unwrap_or_else(|| Box::new(Route::new(app)));
    route.command(app, command);
    *app.route.route.get_mut() = Some(route);
    app.route.busy.set(false);
    None
}

/// What the window has selected, for a test that reads `app.selected_text()` on the state
/// route: the window owns its selection, and this reads it as the window holds it after the
/// last event, never worked out again here. It's for reading only: nothing the App does next
/// acts on it, since in a state window the App never has it (#134). None where the route is
/// off or busy, or hasn't drawn yet, for the App's own.
pub(crate) fn selected_text(app: &App) -> Option<Option<String>> {
    let cell = &app.route;
    if !cell.on || cell.busy.get() {
        return None;
    }
    let route = cell.route.try_borrow().ok()?;
    let route = route.as_ref()?;
    Some(route.client.window.selected_text(&route.client.replica))
}

/// After the App took a request that a test handed it: the server's next turn tells the
/// window, as it does after one that came over its socket (#134).
pub(crate) fn served(app: &mut App) {
    if !app.route.on || app.route.busy.get() || app.route.polling.get() {
        return;
    }
    if app.route.route.get_mut().is_none() {
        // Told as the window comes, not before there's one.
        app.route.busy.set(true);
        let route = Box::new(Route::new(app));
        *app.route.route.get_mut() = Some(route);
        app.route.busy.set(false);
    }
    polled(app);
}

/// After the App polled, on the state route: what it did reaches the window, and what the
/// window copied reaches `outgoing_clipboard`, where a test reads a copy, as a terminal
/// client takes the window's clipboard to the terminal (#134).
pub(crate) fn polled(app: &mut App) {
    app.route.polling.set(false);
    if !app.route.on || app.route.busy.get() {
        return;
    }
    app.route.busy.set(true);
    if let Some(mut route) = app.route.route.get_mut().take() {
        route.settle_acting(app);
        route.hand_clipboard(app);
        *app.route.route.get_mut() = Some(route);
    }
    app.route.busy.set(false);
}

/// Takes the person's `event` through the state route, if it's on, and gives it back if it
/// isn't, for the App to handle itself.
pub(crate) fn handle(app: &mut App, event: Event) -> Option<Event> {
    through_window(app, event, |route, app, event| route.handle(app, event))
}

/// All projects chose a workspace, as a terminal client does.
pub(crate) fn compass_project(app: &mut App, root: &std::path::Path) -> bool {
    through_window(app, (), |route, app, ()| {
        route.settle_acting(app);
        let client = &mut route.client;
        let preview = app.compass().tracked(root).is_none();
        let out = client.window.open_project_compass(
            &mut client.replica,
            root,
            preview,
            app.measure().as_ref(),
        );
        route.out(out);
        route.settle_acting(app);
    })
    .is_none()
}

/// Paths from the window's clipboard keep their line endings. Go
/// through the same paste target as Desktop, including its focus.
pub(crate) fn paste_paths(app: &mut App, paths: Vec<String>) -> Option<Vec<String>> {
    through_window(app, paths, |route, app, paths| {
        route.settle_acting(app);
        let client = &mut route.client;
        let out = client.window.paste_data(
            &mut client.replica,
            cellix_wire::Paste::Paths(paths),
            app.measure().as_ref(),
        );
        route.out(out);
        route.settle_acting(app);
    })
}

fn through_window<T>(
    app: &mut App,
    event: T,
    deliver: impl FnOnce(&mut Route, &mut App, T),
) -> Option<T> {
    if !app.route.on || app.route.busy.get() {
        return Some(event);
    }
    app.route.busy.set(true);
    let mut route = (app.route.route.get_mut().take()).unwrap_or_else(|| Box::new(Route::new(app)));
    deliver(&mut route, app, event);
    route.hand_clipboard(app);
    *app.route.route.get_mut() = Some(route);
    app.route.busy.set(false);
    None
}

/// The state route for one App: the server's end of it, as `Core` keeps it for a state
/// client (its `Link` and what all state clients share), a connection in memory that
/// encodes and decodes every message as a socket does, and the client with its window.
pub(crate) struct Route {
    server: ServerConn,
    conn: ClientConn,
    link: state::Link,
    shared: state::Shared,
    client: Client,
    pictures: cellix_wire::ledger::Held,
    /// Actions that came while the App could only be read, for its next turn.
    acts: Vec<ClientMsg>,
    opened: Option<crate::app::WorkspaceRequest>,
    /// What the window copied last, for the App's `outgoing_clipboard`.
    copied: Option<String>,
    /// How often the App had said something when the window was last told of it.
    said: u64,
    /// How many programs the App had.
    running: usize,
}

/// The most turns one settling takes: past it something keeps sending.
const TURNS: usize = 64;

impl Route {
    /// A state client attaching to `app`'s server: the start and first snapshot a `Core`
    /// sends one that offered state, of the App's view in front.
    fn new(app: &App) -> Self {
        let (mut server, conn) = Pipe::pair();
        // A window of this version, with every minor's surfaces: as the oldest, the server
        // refused Find, suggestions and the rest (#134).
        let mut link =
            state::Link::for_minor(1, 1, cellix_wire::MINOR, cellix_wire::Link::default());
        let mut shared = state::Shared::default();
        let first = link.first(app, &mut shared, app.size().1);
        server.send(&ServerMsg::StateStart(link.start())).unwrap();
        server.send(&ServerMsg::Snapshot(first)).unwrap();
        Self {
            server,
            conn,
            link,
            shared,
            pictures: Default::default(),
            client: Client::new(app.size())
                .with_card_markdown(&crate::card_page::Pages)
                .with_documents(&crate::held_page::HeldPages),
            acts: Vec::new(),
            running: 0,
            opened: None,
            copied: None,
            said: 0,
        }
    }

    /// One turn of each loop: the server takes what the client sent and sends what's due,
    /// and the client takes it. Actions wait in `acts`. Says whether anything moved.
    fn turn(&mut self, app: &App) -> bool {
        let mut moved = false;
        while let Some(msg) = self.server.try_recv() {
            moved = true;
            match msg {
                ClientMsg::Watch(watch) => self.link.watch(watch),
                ClientMsg::WatchFigures(watch) => self.link.watch_figures(watch),
                ClientMsg::Applied { seq } => self.link.applied(seq),
                ClientMsg::Resync(_) => self.link.resync(),
                ClientMsg::Act(_)
                | ClientMsg::Command(WireCommand::RequestQuit | WireCommand::ShowCompass(_)) => {
                    self.acts.push(msg)
                }
                _ => {}
            }
        }
        self.shared.folders.poll(app);
        self.link.poll_pictures();
        // As `Core::step` and `Core::state_for` have it: what the workspace said by itself, and
        // what the window follows.
        let (count, words) = app.said_count();
        if count != self.said && !words.is_empty() {
            self.link.tell(words);
        }
        self.said = count;
        self.link.turns.poll();
        self.link.maps.poll();
        self.link.follows.poll();
        self.link.take_maps(app);
        self.link.take_timeline(app);
        self.link.take_offers(app);
        let (out, _owed) = self.link.due(app, &mut self.shared);
        for msg in &out {
            moved = true;
            self.server.send(msg).unwrap();
        }
        while let Some(msg) = self.conn.try_recv() {
            moved = true;
            if let ServerMsg::Workspace(ask) = msg {
                self.opened = crate::client::request_in(ask);
            } else if let ServerMsg::Bitmap(head) = msg {
                self.pictures.take(head).unwrap();
            } else if let ServerMsg::ForgetBitmaps(ids) = msg {
                self.pictures.forget(&ids);
            } else if Client::wants(&msg) {
                self.client.window.display_cell(
                    app.measure()
                        .cell_pixels()
                        .filter(|_| !app.measure().in_cells()),
                    app.measure().row_air(),
                );
                let out = self.client.take(msg);
                self.out(out);
            }
        }
        moved
    }

    /// Turns until nothing moves, with `app` only to read.
    fn settle(&mut self, app: &App) {
        for _ in 0..TURNS {
            if !self.turn(app) {
                break;
            }
        }
    }

    /// Turns until nothing moves, carrying out the actions that come.
    fn settle_acting(&mut self, app: &mut App) {
        // A program the test started itself is one the person started here: the pane has it.
        let running = app.state_programs_held();
        if running > self.running {
            self.client.window.side.bring();
        }
        self.running = running;
        for _ in 0..TURNS {
            let view = app.test_state_view();
            let was = app.stand_for(view, Some(self.link.behalf()));
            for (id, text) in app.take_program_copies(view) {
                let copy = cellix_wire::state::Change::Copy { id, text };
                self.link.programs.pending.push(copy);
            }
            let pages = self.link.watching().collect();
            app.state_proofread(pages);
            self.link.follow(app);
            self.link.ask.poll(app);
            self.link.poll_comment_delivery(app);
            app.stand_for(view, was);
            let moved = self.turn(app);
            // Expose the workspace request delivered to this window to App tests.
            if let Some(request) = self.opened.take() {
                app.workspace_request = Some(request);
            }
            let acts = std::mem::take(&mut self.acts);
            let acted = !acts.is_empty();
            for message in acts {
                match message {
                    ClientMsg::Act(act) => {
                        let view = app.test_state_view();
                        let was = app.stand_for(view, Some(self.link.behalf()));
                        let launch = state::launches(&act.action).then_some(act.serial);
                        self.link.act(app, &mut self.shared, act);
                        let acted = app.stand_for(view, was);
                        // As `Core::take` has it.
                        if let Some(id) = acted.and_then(|window| window.program) {
                            use cellix_wire::state::Change;
                            self.link.programs.pending.push(match launch {
                                Some(serial) => Change::Launched { id, serial },
                                None => Change::Opened { id, line: None },
                            });
                        }
                    }
                    // One attached terminal, the last-window branch of Core::command_bidden.
                    ClientMsg::Command(WireCommand::RequestQuit) => app.run(Command::Quit),
                    ClientMsg::Command(WireCommand::ShowCompass(open)) => {
                        // A terminal opens its own page. Desktop also
                        // hears about the page through the view summary.
                        if !app.view.desktop {
                            self.link.show_compass(open);
                        }
                        app.set_compass_visible(open);
                    }
                    _ => unreachable!("only actions, Compass and Quit are queued"),
                }
            }
            if acted {
                // The window was told what its own actions said.
                self.said = app.said_count().0;
            }
            if !moved && !acted {
                break;
            }
        }
    }

    fn out(&mut self, out: Vec<Out>) {
        for out in out {
            match out {
                Out::Send(msg) => self.conn.send(&msg).unwrap(),
                // The window's clipboard, kept for the App's `outgoing_clipboard`.
                Out::Clipboard(text) => self.copied = Some(text),
                Out::CommentPicture(_) => panic!("unexpected clipboard request"),
            }
        }
    }

    /// Draws the window into `grid`: the whole of it where it's the App's size, as a state
    /// client's is, and otherwise the App's rows of it, leaving the rest to what draws round
    /// the App, as the workspaces draw their bar under it. The window makes its grid its own
    /// size, so a taller one lost its last rows (#134).
    fn draw(&mut self, app: &App, grid: &mut Grid) {
        // Its foot has what the App's would, as a terminal client tells its window (#153).
        self.client.window.theme = *app.theme();
        self.client.window.foot = app.foot_facts();
        self.client.window.chrome.room = app.view.status_room.get();
        // Just as for input, a test with armed dialogs must wait on its own clock.
        let (now, arm) = app.press_clock();
        let draw_at = now + cellix_components::state::window::QUESTION_WAIT.saturating_sub(arm);
        if (grid.width(), grid.height()) == app.size() {
            self.client.draw_at(grid, &app.measure(), draw_at);
            self.pictures.fill(grid);
            return;
        }
        let blank = cellix_render::Style::default();
        let mut own = Grid::new(1, 1, blank);
        self.client.draw_at(&mut own, &app.measure(), draw_at);
        self.pictures.fill(&mut own);
        let mut parts = own.into_parts();
        let under = std::mem::replace(grid, Grid::new(1, 1, blank)).into_parts();
        let mut cells = under.cells;
        let wide = usize::from(parts.width.min(under.width));
        for y in 0..usize::from(parts.height.min(under.height)) {
            let from = y * usize::from(parts.width);
            let to = y * usize::from(under.width);
            cells[to..to + wide].clone_from_slice(&parts.cells[from..from + wide]);
        }
        let mut paint = under.paint;
        paint.append(&mut parts.paint);
        let mut regions = under.regions;
        regions.append(&mut parts.regions);
        *grid = Grid::from_parts(cellix_render::GridParts {
            width: under.width,
            height: under.height,
            cells,
            paint,
            regions,
            ..parts
        });
    }

    fn request_quit(&mut self, app: &mut App) {
        self.conn
            .send(&ClientMsg::Command(crate::client::quit_request(false)))
            .unwrap();
        self.settle_acting(app);
    }

    /// A test's command, done as the window does it (`Window::command`), drawn first as a
    /// person's key is. One the window has no way to run fails here.
    fn command(&mut self, app: &mut App, command: Command) {
        self.settle_acting(app);
        let mut scratch = Grid::new(1, 1, cellix_render::Style::default());
        self.draw(app, &mut scratch);
        if command == Command::Quit {
            return self.request_quit(app);
        }
        let measure = app.measure();
        let client = &mut self.client;
        let Some(out) = (client.window).command(&mut client.replica, command, measure.as_ref())
        else {
            panic!(
                "a state window has no way to run {command:?}: on the state route a test's \
                 app.run goes through the window's own commands, as a person's does (#134)"
            );
        };
        self.out(out);
        self.settle_acting(app);
        self.hand_clipboard(app);
    }

    /// What the window copied, to `outgoing_clipboard`, where a test reads a copy.
    fn hand_clipboard(&mut self, app: &mut App) {
        if let Some(text) = self.copied.take() {
            app.view.outgoing_clipboard = Some(text);
        }
    }

    /// The person's `event`, as the terminal client on the state route takes it: keys,
    /// pasted text and the mouse go to the window, which acts locally or sends actions. A
    /// resize goes to both ends, and the clock is the server's.
    fn handle(&mut self, app: &mut App, event: Event) {
        // A real client has drawn what changed before the person presses on it.
        self.settle_acting(app);
        let mut scratch = Grid::new(1, 1, cellix_render::Style::default());
        self.draw(app, &mut scratch);
        let input = match event {
            Event::Key(key)
                if crate::client::quit_key(
                    &self.client.window.bindings,
                    key,
                    self.client.recording_keys(),
                ) =>
            {
                return self.request_quit(app);
            }
            Event::Key(key) => Some(crate::client::key_input(key)),
            Event::Paste(text) => {
                let out = self.client.paste(&text, app.measure().as_ref());
                self.out(out);
                None
            }
            Event::Mouse(mouse) => {
                if mouse.kind == cellix_input::MouseKind::Left
                    && let Some(tab) =
                        crate::client::foot_layer(self.client.window.foot_at(mouse.x, mouse.y))
                {
                    self.opened = Some(crate::app::WorkspaceRequest::Above(tab));
                    None
                } else {
                    Some(crate::client::mouse_out(mouse, 1))
                }
            }
            Event::Resize(cols, rows) => {
                app.handle(Event::Resize(cols, rows));
                let out = self.client.resize((cols, rows));
                self.out(out);
                None
            }
            Event::Tick => {
                app.handle(Event::Tick);
                let watched = self.link.tree.watching().collect();
                self.shared.folders.look(app, &watched, Instant::now());
                self.shared.asking.moved(app);
                None
            }
        };
        if let Some(input) = input {
            // The same clock and row delay as a frame App test. A test
            // that arms its dialogs must wait the full interval.
            let (now, arm) = app.press_clock();
            let elapsed = cellix_components::state::window::QUESTION_WAIT.saturating_sub(arm);
            let out = self.client.window.input_at(
                &mut self.client.replica,
                &input,
                app.measure().as_ref(),
                now + elapsed,
            );
            self.out(out);
        }
        self.settle_acting(app);
    }
}

mod route_tests {
    use super::*;
    use cellix_input::KeyEvent;

    fn screen(app: &App) -> String {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        text_of(&grid)
    }

    #[test]
    fn the_app_route_delivers_both_compass_visibility_commands() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (120, 40));
        app.use_desktop("dark".into());
        app.route.set(true);
        assert!(!app.summary().compass);
        app.run(Command::ShowCompass);
        let text = screen(&app);
        assert!(
            text.contains("All projects") && app.summary().compass,
            "{text}"
        );
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Esc)));
        let text = screen(&app);
        assert!(
            !text.contains("All projects") && !app.summary().compass,
            "{text}"
        );
    }

    /// Search owns ordinary keys, but the terminal client handles Quit
    /// above the search field and still asks about the dirty file.
    #[test]
    fn both_quit_requests_from_state_search_ask_about_unsaved_edits() {
        for shortcut in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(dir.path()).unwrap();
            let file = root.join("notes.txt");
            std::fs::write(&file, "original\n").unwrap();
            let mut app = App::new(root, (120, 40));
            app.route.set(true);
            app.open(&file).unwrap();
            let _ = screen(&app);
            app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Char('x'))));
            assert!(screen(&app).contains("xoriginal"));
            app.run(Command::FindInProject);
            app.handle(Event::Paste("notes".into()));
            assert!(screen(&app).contains("SEARCH"));
            if shortcut {
                app.handle(Event::Key(KeyEvent::ctrl('q')));
            } else {
                app.run(Command::Quit);
            }
            let question = screen(&app);
            assert!(question.contains("Don't Save"), "{question}");
            assert!(!app.quit);
            app.press_button("Cancel");
            assert!(!app.quit);
            assert!(!screen(&app).contains("Don't Save"));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "original\n");
            let id = app.route.window(|w| w.active()).flatten().unwrap();
            assert!(app.state_buffer(id).unwrap().text().contains("xoriginal"));
        }
    }

    /// What an agent opens with `cellix open` comes to the front of a state window, in the pane
    /// with the keys and from behind a page, as on frames. What the window opens itself stays
    /// its own.
    #[test]
    fn a_file_an_agent_opens_comes_to_the_front_of_a_state_window() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("plan.txt"), "first step\n").unwrap();
        let mut app = App::new(root.clone(), (120, 30));
        app.route.set(true);
        app.open(&root.join("notes.txt")).unwrap();
        assert!(screen(&app).contains("1   one"));
        app.run(Command::SplitPane);
        app.run(Command::OpenSettings);
        assert!(!screen(&app).contains("1   one"));
        let (opened, answer) = std::sync::mpsc::channel();
        let path = root.join("plan.txt");
        app.serve(cellix_agent::Request::Open { path, opened });
        assert_eq!(answer.try_recv().unwrap(), "Opened plan.txt");
        let shown = screen(&app);
        assert!(
            shown.contains("1 one") && shown.contains("1 first step"),
            "{shown}"
        );
        // The person goes back to the other tab, and nothing sent later takes them from it.
        let plan = app.route.window(|w| w.active());
        app.run(Command::NextTab);
        let front = app.route.window(|w| w.active());
        assert_ne!(front, plan);
        let _ = screen(&app);
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Down)));
        assert_eq!(app.route.window(|w| w.active()), front);
    }

    /// `harness/x test-state` runs the App suite with every App on the state route. This is
    /// what makes that mean something: on the route an App test's screen is what a state
    /// client's window drew from the server's batches, not the App's own frame, and its keys
    /// reach the App only as the window's actions, carried out by the server.
    #[test]
    fn the_app_suites_state_mode_draws_and_types_through_a_state_window() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), "one\ntwo\n").unwrap();
        let mut app = App::new(root.clone(), (100, 30));
        app.route.set(false);
        app.open(&root.join("notes.txt")).unwrap();
        let details = |screen: &str| screen.contains("UTF-8") && screen.contains("▪ notes.txt");
        let frame = screen(&app);
        // The code stands as far from its number on both routes.
        assert!(
            details(&frame) && frame.contains("1   one") && frame.contains("Ln 1, Col 1"),
            "{frame}"
        );
        assert!(app.route.window(|w| w.active()).is_none());

        app.route.set(true);
        let state = screen(&app);
        assert!(
            details(&state) && state.contains("1   one") && state.contains("Ln 1, Col 1"),
            "{state}"
        );
        // Both routes show file details now (#195). A caret move in the state
        // window changes only its own view, even as the file is shared.
        let down = Event::Key(KeyEvent::plain(cellix_input::Key::Down));
        app.handle(down.clone());
        let moved = screen(&app);
        assert!(moved.contains("Ln 2, Col 1"), "{moved}");
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Up)));
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Char('x'))));
        let tab = app
            .state_shell()
            .tabs
            .iter()
            .find(|t| t.label == "notes.txt")
            .unwrap()
            .id;
        assert_eq!(app.state_buffer(tab).unwrap().text(), "xone\ntwo\n");
        let typed = screen(&app);
        assert!(
            typed.contains("1   xone") && typed.contains("Ln 1, Col 2"),
            "{typed}"
        );
        assert!(details(&typed), "{typed}");
        assert_eq!(app.route.window(|w| w.active()), Some(Some(tab)));
        app.handle(down);
        let moved = screen(&app);
        assert!(moved.contains("Ln 2, Col 2"), "{moved}");

        // Back on frames, the same App draws itself, with the edit the window sent.
        app.route.set(false);
        let back = screen(&app);
        assert!(
            details(&back) && back.contains("xone") && back.contains("Ln 1, Col"),
            "{back}"
        );
        assert!(app.route.window(|w| w.active()).is_none());
    }
}
