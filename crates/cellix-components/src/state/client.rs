//! A client's side of the state route, the same in the terminal, Desktop and the tests: it
//! takes the server's state messages into the replica, lets the window follow them, and says
//! what goes back. The transport and the presenting of the grid are the caller's.

use std::rc::Rc;
use std::time::Instant;

use cellix_render::{Grid, Measure};
use cellix_wire::state::Resync;
use cellix_wire::{ClientMsg, Input, ServerMsg};

use super::{Kept, Out, Problem, Replica, Window};

#[derive(Debug, Default)]
pub struct Client {
    /// The terminal owns the layer above its workspaces. Keep only the newest
    /// complete reading and the private replies it has yet to take.
    pub machine: Machine,
    pub replica: Replica,
    pub window: Window,
    /// What was wrong with batches that came, oldest first, for tests and logs.
    pub problems: Vec<Problem>,
    /// Where a window on an earlier connection stood, to stand there once this one's server
    /// starts the state route.
    carried: Option<Kept>,
    /// A file was named as it opened, which keeps the keyboard from the agent in front.
    named: bool,
    markdown: Option<&'static dyn crate::markdown::Markdown>,
    documents: Option<&'static dyn crate::document::Documents>,
    /// When the input being dispatched was read, where the loop says.
    read: Option<Instant>,
    /// When the screen was last presented, till a look for input finds none waiting: input
    /// read before then may have been typed before what it shows, so none of its time counts.
    unsettled: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Machine {
    pub generation: u64,
    pub revision: u64,
    pub sample: Option<Box<cellix_wire::machine::Sample>>,
    pub notice: Option<cellix_wire::machine::Notice>,
    pub stopped: Option<cellix_wire::machine::Notice>,
}

impl Machine {
    fn take(&mut self, applied: super::replica::Applied) {
        use cellix_wire::machine::Notice;
        if let Some(sample) = applied.machine
            && sample.generation == self.generation
            && sample.revision > self.revision
        {
            self.revision = sample.revision;
            self.sample = Some(sample);
        }
        if let Some(reply) = applied.machine_reply {
            match reply {
                Notice::Stopped { .. } => self.stopped = Some(reply),
                Notice::Go {
                    generation,
                    revision,
                    ..
                }
                | Notice::Asked {
                    generation,
                    revision,
                    ..
                } if generation == self.generation && revision <= self.revision => {
                    // One to a press that a newer reading crossed still answers it: whoever
                    // pressed knows which reading that was.
                    self.notice = Some(reply)
                }
                _ => {}
            }
        }
    }
}

impl Client {
    /// Each opening owns one whole reading. Forget the prior generation
    /// immediately, including a private answer that has yet to be drawn.
    pub fn watch_machine(&mut self, opening: u64) -> Vec<Out> {
        use cellix_wire::machine::{MOST_ROWS, Press};
        use cellix_wire::state::{Action, MACHINE_SINCE, SHELL};
        let old = self.machine.generation;
        if old == opening || self.replica.minor < MACHINE_SINCE {
            return Vec::new();
        }
        self.machine.generation = opening;
        self.machine.revision = 0;
        self.machine.sample = None;
        self.machine.notice = None;
        let (generation, rows) = if opening == 0 {
            (old, 0)
        } else {
            (opening, MOST_ROWS as u32)
        };
        let press = Press::Watch { generation, rows };
        self.window
            .act_on(&self.replica, SHELL, Action::Machine(press))
    }

    /// Shows documents as pages, laid out by the host. Without it they're their source.
    pub fn with_documents(mut self, with: &'static dyn crate::document::Documents) -> Self {
        self.documents = Some(with);
        self
    }

    /// Use the host’s Markdown layout on every connection. A client without a
    /// page renderer keeps the complete original words, including the markup.
    pub fn with_card_markdown(mut self, markdown: &'static dyn crate::markdown::Markdown) -> Self {
        self.markdown = Some(markdown);
        self
    }

    pub fn new(size: (u16, u16)) -> Self {
        Self {
            window: Window::new(size, 0),
            ..Self::default()
        }
    }

    /// A client for a new connection, whose window stands where `kept` stood once the server
    /// starts the state route. Until then, and if it never does, nothing of the old one is
    /// drawn or sent.
    pub fn resuming(size: (u16, u16), kept: Option<Kept>) -> Self {
        Self {
            carried: kept,
            ..Self::new(size)
        }
    }

    /// A file was named at the command line: it has the keyboard from the first key, without
    /// waiting for the server to say which document it is.
    pub fn keeping_keys_in_file(mut self, named: bool) -> Self {
        self.named = named;
        self
    }

    /// Where the window stands, to carry to the next connection: where it was carried from
    /// if the route hasn't started here yet.
    pub fn kept(&self) -> Option<Kept> {
        if self.replica.started() {
            Some(self.window.kept(&self.replica))
        } else {
            self.carried.clone()
        }
    }

    /// The server has started the state route, so the window draws.
    pub fn started(&self) -> bool {
        self.replica.started()
    }

    /// Whether Settings is recording a command's new keys, so the window around this one
    /// leaves every key to it, Quit's too.
    pub fn recording_keys(&self) -> bool {
        self.window.recording_keys(&self.replica)
    }

    /// The server spoke a state this side can't read, twice: the caller connects again on
    /// frames.
    pub fn unreadable(&self) -> bool {
        self.replica.unreadable()
    }

    /// Whether a message is the state route's, for `take`.
    pub fn wants(msg: &ServerMsg) -> bool {
        matches!(
            msg,
            ServerMsg::StateStart(_)
                | ServerMsg::Snapshot(_)
                | ServerMsg::Delta(_)
                | ServerMsg::Reply(_)
                | ServerMsg::StoredPaste { .. }
        )
    }

    /// Takes one of the state route's messages and says what to send and copy. Any other
    /// message is left to the caller, and taking one here does nothing.
    pub fn take(&mut self, msg: ServerMsg) -> Vec<Out> {
        let mut out = Vec::new();
        match msg {
            ServerMsg::StateStart(start) => {
                // Again, after a reconnect or a restart: the window stands where it stood,
                // found by path among the new server's tabs.
                let kept = self.kept();
                self.carried = None;
                let size = self.window.size;
                let cell = self.window.picture_cell();
                let sheet = self.window.side.sheet;
                self.machine = Machine::default();
                self.replica = Replica::new(&start);
                self.window = match kept {
                    Some(kept) => Window::resumed(size, start.epoch, kept),
                    None => Window::new(size, start.epoch),
                };
                self.window.side.file_named = std::mem::take(&mut self.named);
                self.window.preview_cell(cell);
                self.window.side.sheet = sheet;
                self.window.views_above = sheet.is_some();
                self.window.set_comment_markdown(self.markdown);
            }
            ServerMsg::Snapshot(snapshot) => {
                let seq = snapshot.seq;
                match self.replica.snapshot(snapshot) {
                    Ok(applied) => {
                        self.machine.revision = 0;
                        self.machine.sample = None;
                        self.machine.notice = None;
                        out = self.window.applied(&mut self.replica, &applied);
                        out.push(Out::Send(ClientMsg::Applied { seq }));
                    }
                    // Another epoch's: the reconnect under way brings its own.
                    Err(Problem::Epoch) => self.problems.push(Problem::Epoch),
                    Err(problem) => {
                        out.push(self.resync());
                        self.problems.push(problem);
                    }
                }
            }
            ServerMsg::Delta(delta) => match self.replica.delta(delta) {
                Ok(Some(applied)) => {
                    let seq = applied.seq;
                    out = self.window.applied(&mut self.replica, &applied);
                    self.machine.take(applied);
                    out.push(Out::Send(ClientMsg::Applied { seq }));
                }
                Ok(None) => {}
                Err(Problem::Epoch) => self.problems.push(Problem::Epoch),
                Err(problem) => {
                    out.push(self.resync());
                    self.problems.push(problem);
                }
            },
            ServerMsg::Reply(reply) => self.window.reply(&self.replica, &reply),
            ServerMsg::StoredPaste {
                number,
                paths,
                warning,
            } => {
                out = self
                    .window
                    .stored_paste(&mut self.replica, number, paths, warning);
            }
            _ => {}
        }
        out
    }

    /// Asks for everything again after the last batch that fitted.
    fn resync(&self) -> Out {
        Out::Send(ClientMsg::Resync(Resync {
            last_good: self.replica.seq,
            ids: Vec::new(),
        }))
    }

    /// Takes the person's input, placed with the client's `measure`.
    pub fn input(&mut self, input: &Input, measure: &dyn Measure) -> Vec<Out> {
        let mut now = self.read.unwrap_or_else(Instant::now);
        if let Some(shown) = self.unsettled {
            now = now.min(shown);
        }
        self.window.input_at(&mut self.replica, input, measure, now)
    }

    /// The input about to be dispatched was read at `at`; none, just now.
    pub fn reading(&mut self, at: Option<Instant>) {
        self.read = at;
    }

    /// The screen was presented just now, and the loop says when a look finds no input
    /// waiting (`quiet`).
    pub fn settle_on_quiet(&mut self) {
        self.unsettled = Some(Instant::now());
    }

    /// A look for input after the last presentation found none waiting.
    pub fn quiet(&mut self) {
        self.unsettled = None;
    }

    /// Whether anything on the screen is timed before it takes an answer.
    pub fn timing(&self) -> bool {
        self.started() && self.window.timing()
    }

    /// Text pasted (`Window::paste`).
    pub fn paste(&mut self, text: &str, measure: &dyn Measure) -> Vec<Out> {
        self.window.paste(&mut self.replica, text, measure)
    }

    /// What the window last drew is on the person's screen now (`Window::presented`).
    pub fn presented(&mut self) {
        self.window.presented();
    }

    /// What the window last drew went on the screen at `now` (`Window::presented_at`).
    pub fn presented_at(&mut self, now: std::time::Instant) {
        self.window.presented_at(now);
    }

    /// The screen shows none of this window now (`Window::unseen`).
    pub fn unseen(&mut self) {
        self.window.unseen();
    }

    /// What the window asks once the pointer has rested on a word long enough, after it's
    /// drawn (`Window::rested`).
    pub fn rested(&mut self, now: std::time::Instant) -> Vec<Out> {
        let mut out = self.window.rested(&self.replica, now);
        out.extend(self.window.tell_standing(&self.replica, now));
        out.extend(self.window.step_held(&mut self.replica, now));
        out
    }

    /// When the window wants drawing again by itself (`Window::wake`).
    pub fn wake(&self) -> Option<std::time::Instant> {
        self.window.wake()
    }

    /// The pointer's shape over what's under it, as the frame route's server would say it.
    pub fn pointer(&self) -> cellix_wire::Pointer {
        self.window.pointer(&self.replica)
    }

    /// Give the window its cell before the first snapshot and whenever
    /// density changes. A page may need new pixels with no change in rows.
    pub fn resize_display(
        &mut self,
        size: (u16, u16),
        cell: Option<(u32, u32)>,
        rows_tall: f32,
    ) -> Vec<Out> {
        if self.window.display_cell(cell, rows_tall) && self.started() {
            return self.window.resize(&mut self.replica, size);
        }
        self.resize(size)
    }

    /// The window's new size, and the lines it now wants.
    pub fn resize(&mut self, size: (u16, u16)) -> Vec<Out> {
        if self.window.size == size {
            return Vec::new();
        }
        self.window.resize(&mut self.replica, size)
    }

    /// Draws the window with the client's `measure`, in the window's theme.
    pub fn draw(&mut self, grid: &mut Grid, measure: &Rc<dyn Measure>) {
        self.draw_at(grid, measure, std::time::Instant::now());
    }

    /// The same clock as presentation and input, for rows that must stand before a press.
    pub fn draw_at(&mut self, grid: &mut Grid, measure: &Rc<dyn Measure>, now: std::time::Instant) {
        // Review's page keeps the measure it's drawn by, as on the frame route.
        self.window.review.view.measure = Some(measure.clone());
        self.window.set_documents(self.documents, measure);
        self.window.draw_at(&self.replica, grid, &**measure, now);
    }
}
