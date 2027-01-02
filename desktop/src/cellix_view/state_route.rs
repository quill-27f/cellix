//! Desktop drawn from the workspace's data (#111, #115): the view offers the state
//! route unless `CELLIX_STATE=off`, and once its server starts it the view
//! hosts `cellix_components::state::Client`, as the terminal client does. The window draws
//! its own grid with Desktop's pixel measure, scrolls the lines it holds and shows typed
//! letters at once; the server's next update confirms or corrects them. `grid_paint` paints
//! that grid as it paints a frame.

use cellix_components::state;
use cellix_components::theme::Theme;
use cellix_render::{FontMeasure, Grid, Measure};
use cellix_wire::{ClientMsg, ServerMsg};

use super::{CellixView, Heard};

/// A server sends a pathless tab's path empty from 1.22: a place kept on one before would be
/// taken for a file of the tab's title.
const PATHS_FROM: u16 = 22;

#[derive(Default)]
pub(super) struct Route {
    /// The state version this view offers.
    pub(super) offer: u16,
    client: Option<state::Client>,
    /// Where the window stood on the link before, with that link's server's minor, for the
    /// next server's start of the route to find.
    kept: Option<(state::Kept, u16)>,
    /// The state route spoke something this view can't read, twice: it takes frames.
    frames_only: bool,
    /// The grid the window last drew.
    pub(super) drawn: Option<Grid>,
    /// What's shown is the window's grid, not the last frame's.
    pub(super) shown: bool,
    /// Something changed what the window draws since it last drew.
    pub(super) dirty: bool,
    /// Desktop's own measure, made for the cell and font it's for.
    measure: Option<(Key, std::rc::Rc<dyn Measure>)>,
    /// Compass, as the last summary on this link said, kept apart from `CellixView::summary`,
    /// which is handed on: only a change opens or closes the window's page.
    compass: Option<bool>,
    waiting: usize,
}

/// What a measure is made for: the cell's width, row and line in pixels, and the family.
type Key = (usize, usize, usize, String);

impl Route {
    pub(super) fn new() -> Self {
        Self {
            offer: offered(),
            ..Self::default()
        }
    }
}

/// The state version a view offers: none with `CELLIX_STATE=off`, which has the server draw
/// its frames, as in the terminal (#115 step 6).
fn offered() -> u16 {
    if std::env::var("CELLIX_STATE").as_deref() == Ok("off") {
        0
    } else {
        cellix_wire::state::VERSION
    }
}

impl CellixView {
    /// The state version said in a Hello: none once the route couldn't be read.
    pub(super) fn state_offer(&self) -> u16 {
        if self.route.frames_only {
            0
        } else {
            self.route.offer
        }
    }

    /// A new link: where the window stood goes on, for the new server to find once it starts
    /// the route; the old link's replica doesn't. Its last grid stays shown, stale, until
    /// the new link draws.
    pub(super) fn state_reconnect(&mut self) {
        let minor = self.welcome.as_ref().map(|w| w.minor);
        let kept = (self.route.client.take())
            .and_then(|client| client.kept())
            .or_else(|| self.route.kept.take().map(|(kept, _)| kept));
        self.route.kept = kept.zip(minor);
        self.route.dirty = false;
        self.route.compass = None;
        self.route.waiting = 0;
    }

    /// Whether the window draws from the workspace's data.
    pub(crate) fn drawing_state(&self) -> bool {
        (self.route.client.as_ref()).is_some_and(state::Client::started)
    }

    /// Whether Settings here is recording a command's new keys.
    pub(super) fn state_records_keys(&self) -> bool {
        (self.route.client.as_ref()).is_some_and(state::Client::recording_keys)
    }

    /// Takes a message of the state route into the window, or hands it back.
    pub(super) fn take_state(&mut self, msg: ServerMsg) -> Option<ServerMsg> {
        if !state::Client::wants(&msg) {
            return Some(msg);
        }
        // As a frame: never one from a new link before its welcome.
        let minor = self.welcome.as_ref().map(|w| w.minor)?;
        let size = self.window_size();
        let display = self.display();
        let cell = display.cell.map(|(w, h)| (w.into(), h.into()));
        let route = &mut self.route;
        let client = route.client.get_or_insert_with(|| {
            let kept = (route.kept.take())
                .filter(|(_, old)| *old >= PATHS_FROM && minor >= PATHS_FROM)
                .map(|(kept, _)| kept);
            state::Client::resuming(size, kept)
        });
        let snapshot = matches!(msg, ServerMsg::Snapshot(_));
        let start = matches!(msg, ServerMsg::StateStart(_));
        let problems = client.problems.len();
        if snapshot {
            client.window.display_cell(cell, display.rows_tall);
        }
        let out = client.take(msg);
        // A new window, which opens Compass's page where the server's view has it open.
        if start && route.compass == Some(true) {
            client.window.show_compass(&client.replica, true);
        }
        if snapshot && client.started() && client.problems.len() == problems {
            self.stale = false;
            route.shown = true;
        }
        let unreadable = client.unreadable();
        route.dirty = true;
        self.state_out(out);
        if unreadable {
            // Twice something it can't read: the frames still say everything.
            self.route.frames_only = true;
            self.route.client = None;
            self.route.kept = None;
            self.stale = true;
            self.heard.push(Heard::FramesOnly);
        }
        None
    }

    /// The person's input, to the window drawn from data: what it can do itself it does at
    /// once, and what changes the workspace goes as actions. Says whether it took `msg`.
    pub(super) fn state_input(&mut self, msg: &ClientMsg) -> bool {
        if !self.drawing_state() {
            return false;
        }
        // Open setup through a numbered act. Keystrokes entered before its first
        // reply then belong to the form, even over SSH with a file underneath.
        if let ClientMsg::Command(wire) = msg {
            use cellix_components::commands::{COMMANDS, goes_by, on_setup};
            use cellix_input::Command;
            use cellix_wire::WireCommand;
            let command = match wire {
                WireCommand::Run(name) => COMMANDS
                    .iter()
                    .find(|(title, c)| on_setup(*c) && goes_by(title, name))
                    .map(|(_, c)| *c),
                WireCommand::SetupProjectHarness => Some(Command::SetupProjectHarness),
                WireCommand::AdoptProjectHarness => Some(Command::AdoptProjectHarness),
                WireCommand::ManageProjectHarness => Some(Command::ManageProjectHarness),
                _ => None,
            };
            let Some(command) = command else {
                return false;
            };
            self.draw_state();
            let (Some((_, measure)), Some(client)) = (&self.route.measure, &mut self.route.client)
            else {
                return false;
            };
            let Some(out) = client
                .window
                .command(&mut client.replica, command, &**measure)
            else {
                return false;
            };
            self.route.dirty = true;
            self.state_out(out);
            return true;
        }
        if !matches!(
            msg,
            ClientMsg::Input(_) | ClientMsg::Paste(_) | ClientMsg::Drop { .. }
        ) {
            return false;
        }
        // Presses land where the window last drew, so it has drawn what's shown.
        self.draw_state();
        self.restart_blink();
        let (measure, client) = (&self.route.measure, &mut self.route.client);
        let (Some((_, measure)), Some(client)) = (measure, client) else {
            // No frame view may take input meant for a state window.
            return true;
        };
        let out = match msg {
            ClientMsg::Input(input) => client.input(input, &**measure),
            ClientMsg::Paste(paste) => {
                client
                    .window
                    .paste_data(&mut client.replica, paste.clone(), &**measure)
            }
            ClientMsg::Drop { x, y, items } => {
                client
                    .window
                    .drop_items(&mut client.replica, (*x, *y), items)
            }
            _ => unreachable!(),
        };
        // The window takes the mouse's moves itself, so it, not the server, says the
        // pointer's shape for where the mouse now is.
        self.pointer = client.pointer();
        self.route.dirty = true;
        self.state_out(out);
        true
    }

    pub(crate) fn comment_clipboard(&mut self, number: u64, picture: Option<cellix_wire::Picture>) {
        if let Some(client) = &mut self.route.client {
            let out = client
                .window
                .comment_clipboard(&client.replica, number, picture);
            self.route.dirty = true;
            self.state_out(out);
        }
    }

    fn state_out(&mut self, out: Vec<state::Out>) {
        for out in out {
            match out {
                state::Out::Send(msg) => {
                    if let Some(link) = &mut self.link {
                        link.send(&msg);
                    }
                }
                state::Out::Clipboard(text) => self.heard.push(Heard::Clipboard(text)),
                state::Out::CommentPicture(number) => {
                    self.heard.push(Heard::CommentPicture(number))
                }
            }
        }
    }

    /// Opens or closes the window's Compass page as the server's view has it, as Desktop's
    /// Show Compass left it there, where a summary says so anew: one with nothing new of it,
    /// on its way as the person closed the page, doesn't bring it back.
    pub(super) fn state_compass(&mut self, open: bool) {
        if self.route.compass.replace(open) == Some(open) {
            return;
        }
        if let Some(client) = &mut self.route.client {
            client.window.show_compass(&client.replica, open);
            self.route.dirty = true;
        }
    }

    /// Keep the workspace count after Desktop takes the summary for its own bell.
    pub(super) fn state_waiting(&mut self, summary: &cellix_wire::Summary) {
        let waiting = summary
            .inbox
            .iter()
            .filter(|row| {
                cellix_components::want::Want::of_row(&format!("{:?}", row.kind), Some(&row.key))
                    .needs_you()
            })
            .count();
        if self.route.waiting != waiting {
            self.route.waiting = waiting;
            self.route.dirty = true;
        }
    }

    /// Whether the person closed the window's Compass page since the last summary, which still
    /// says it's open. It stays closed till a summary says anew that it's open, so what asks
    /// for it meanwhile goes on waiting, and one that says it went, read on its own, is no
    /// answer to that.
    pub(crate) fn closed_compass(&self) -> bool {
        self.route.compass == Some(true)
            && (self.route.client.as_ref())
                .is_some_and(|client| client.started() && !client.window.compass.is_shown())
    }

    /// Has it offer the state route, whatever `CELLIX_STATE` says.
    #[cfg(all(test, unix))]
    pub(crate) fn offer_state(&mut self) {
        self.route.offer = cellix_wire::state::VERSION;
    }

    /// The window's new size, and the lines it now wants.
    pub(super) fn state_resize(&mut self) {
        let size = self.window_size();
        let display = self.display();
        let cell = display.cell.map(|(w, h)| (w.into(), h.into()));
        if let Some(client) = &mut self.route.client {
            let out = client.resize_display(size, cell, display.rows_tall);
            self.route.dirty = true;
            self.state_out(out);
        }
    }

    fn window_size(&self) -> (u16, u16) {
        let display = self.display();
        (display.cols, display.rows)
    }

    /// Draws the window into its grid where something changed, in the person's theme and
    /// with Desktop's measure.
    /// The state window's grid is painted where the person sees it.
    pub(super) fn state_presented(&mut self) {
        if self.route.shown
            && let Some(client) = &mut self.route.client
        {
            client.presented();
            let out = client.rested(std::time::Instant::now());
            self.state_out(out);
        }
    }

    /// Not painted since the last poll, behind or minimised: a state window's question in it
    /// stands unseen, its time starting again at the next paint.
    pub(super) fn state_unseen(&mut self) {
        if let Some(client) = &mut self.route.client {
            client.unseen();
        }
    }

    /// When the state window wants drawing again by itself (`state::Client::wake`).
    pub(super) fn state_wake(&self) -> Option<std::time::Instant> {
        self.route.client.as_ref().and_then(|client| client.wake())
    }

    pub(super) fn draw_state(&mut self) {
        // A view on frames never makes a measure.
        if !self.drawing_state() {
            return;
        }
        self.measure_for_layout();
        let due = (self.state_wake()).is_some_and(|at| std::time::Instant::now() >= at);
        if !self.route.dirty && !due && self.route.drawn.is_some() {
            return;
        }
        let theme = self.state_theme();
        let (Some(client), Some((_, measure))) = (&mut self.route.client, &self.route.measure)
        else {
            return;
        };
        if !client.started() {
            return;
        }
        client.window.theme = theme;
        client.window.foot.waiting = self.route.waiting;
        let mut grid = Grid::new(1, 1, cellix_render::Style::default());
        client.draw(&mut grid, measure);
        // Its pictures' pixels, sent once as bitmaps, as a frame's are.
        self.held.fill(&mut grid);
        self.route.drawn = Some(grid);
        self.route.dirty = false;
    }

    /// The person's theme, never the server's: Desktop's setting, and the system's light or
    /// dark where it follows that.
    fn state_theme(&self) -> Theme {
        let name = match self.theme.as_deref() {
            None | Some("auto" | "system") if self.light => "light",
            None | Some("auto" | "system") => "dark",
            Some(name) => name,
        };
        Theme::named(Some(name))
    }

    /// Makes the measure again where the cell or the font changed.
    fn measure_for_layout(&mut self) {
        let display = self.display();
        let Some((width, row)) = display.cell else {
            return;
        };
        let family = self.settings.font.resolved().to_string();
        let line = (f32::from(row) / display.rows_tall).round().max(1.) as usize;
        let key = (usize::from(width), usize::from(row), line, family);
        if self.route.measure.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let measure = FontMeasure::for_family(key.0, key.1, &key.3).with_type_row(key.2);
        self.route.measure = Some((key, std::rc::Rc::new(measure)));
        self.route.dirty = true;
    }

    /// Unconfirmed edits the window shows.
    #[cfg(test)]
    pub(crate) fn state_pending(&self) -> usize {
        self.route.client.as_ref().map_or(0, |c| c.window.pending())
    }
}

#[cfg(all(test, unix))]
mod tests;
