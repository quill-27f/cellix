//! A client's side of the state route, the same in the terminal, Desktop and the tests: it
//! takes the server's state messages into the replica, lets the window follow them, and says
//! what goes back. The transport and the presenting of the grid are the caller's.

use std::rc::Rc;

use cellix_render::{Grid, Measure};
use cellix_wire::state::Resync;
use cellix_wire::{ClientMsg, Input, ServerMsg};

use super::{Kept, Out, Problem, Replica, Window};

#[derive(Debug, Default)]
pub struct Client {
    pub replica: Replica,
    pub window: Window,
    /// What was wrong with batches that came, oldest first, for tests and logs.
    pub problems: Vec<Problem>,
    /// Where a window on an earlier connection stood, to stand there once this one's server
    /// starts the state route.
    carried: Option<Kept>,
    markdown: Option<&'static dyn crate::markdown::Markdown>,
}

impl Client {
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
                self.replica = Replica::new(&start);
                self.window = match kept {
                    Some(kept) => Window::resumed(size, start.epoch, kept),
                    None => Window::new(size, start.epoch),
                };
                self.window.set_comment_markdown(self.markdown);
            }
            ServerMsg::Snapshot(snapshot) => {
                let seq = snapshot.seq;
                match self.replica.snapshot(snapshot) {
                    Ok(applied) => {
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
        self.window.input(&mut self.replica, input, measure)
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

    /// When the window wants drawing again by itself (`Window::wake`).
    pub fn wake(&self) -> Option<std::time::Instant> {
        self.window.wake()
    }

    /// The pointer's shape over what's under it, as the frame route's server would say it.
    pub fn pointer(&self) -> cellix_wire::Pointer {
        self.window.pointer(&self.replica)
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
        self.window.draw_at(&self.replica, grid, &**measure, now);
    }
}
