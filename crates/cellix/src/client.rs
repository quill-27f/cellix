//! The terminal client's side of a workspace (docs/plans/server-client.md §5.1). The window
//! keeps what belongs to the machine (the workspace bar, the layer above every workspace, the
//! first screen's chooser) and holds each workspace as a `Space`: its `App` right here
//! (`Local`), or a connection to the server that holds it (`Remote`), whose frames it shows.
//!
//! `Space` answers what `Workspaces`, `above.rs` and the terminal loop ask of a workspace.
//! `Local` asks the `App`, exactly as before there was a server. `Remote` sends a message, or
//! reads what the server last said: its `Summary`, the facts of its last frame, the grid.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use cellix_components::state;
use cellix_components::want::Want;
use cellix_input::{Command, Event, Key, KeyEvent, MouseEvent, MouseKind};
use cellix_render::{Grid, Measure, Rect, Style};
use cellix_wire as wire;
use wire::{ClientConn, ClientMsg, ServerMsg, WireCommand};

use crate::above::{Card, Tab};
use crate::agents::Row;
use crate::app::view::measure_for;
use crate::app::{App, TileState, WorkspaceRequest};
use crate::compass::Compass;
use crate::inbox::{Listed, Waiting};
use crate::theme::Theme;

/// Quit belongs to the terminal window even when a field has the
/// keyboard. Recording a shortcut is the one place that listens for it.
pub(crate) fn quit_key(keys: &crate::keys::Bindings, key: KeyEvent, recording: bool) -> bool {
    !recording && keys.command(key) == Some(Command::Quit)
}

pub(crate) fn quit_request(closing_workspace: bool) -> WireCommand {
    if closing_workspace {
        WireCommand::CloseWorkspace
    } else {
        WireCommand::RequestQuit
    }
}

/// One workspace as the window holds it.
pub enum Space {
    /// The `App` itself, in this process: `cellix --wait`, `CELLIX_SERVER=local`, Windows,
    /// and the tests that build `Workspaces` over real `App`s.
    Local(Box<App>),
    /// A workspace held by its server, shown from the frames it sends.
    Remote(Box<Remote>),
}

/// The tests reach the `App` of a local workspace as before (`spaces.list[1].space.inbox`).
/// Never outside tests: a remote workspace has no `App` here.
#[cfg(test)]
impl std::ops::Deref for Space {
    type Target = App;

    fn deref(&self) -> &App {
        self.as_local().expect("a local workspace")
    }
}

#[cfg(test)]
impl std::ops::DerefMut for Space {
    fn deref_mut(&mut self) -> &mut App {
        self.as_local_mut().expect("a local workspace")
    }
}

impl From<App> for Space {
    fn from(app: App) -> Self {
        Self::Local(Box::new(app))
    }
}

/// Whether a server of this version lets go of a view's drags at a `Resize`: any from 0.41.3.
/// Not one for being of this window's own version, which is 0.41.2 till that release is made.
fn lets_go_of_drags(version: &str) -> bool {
    let mut parts = version
        .split(['.', '-'])
        .map(|part| part.parse::<u32>().ok());
    let mut part = || parts.next().flatten().unwrap_or(0);
    (part(), part(), part()) >= (0, 41, 3)
}

impl Space {
    pub fn local(app: App) -> Self {
        app.into()
    }

    /// The window has presented what it drew of this workspace.
    #[cfg(test)]
    pub fn presented(&mut self) {
        // A window with nothing to say which workspace is seen, as `Workspaces::show_seen`
        // does, shows the one it presents (#185).
        if let Self::Remote(remote) = self
            && remote.covered_said.is_none()
        {
            remote.say_covered(false);
        }
        if let Some(seq) = self.take_unacked() {
            self.acknowledge(seq);
        }
    }

    /// The frame the window just presented, to acknowledge once the keys that were waiting
    /// before it have gone (`acknowledge`).
    pub fn take_unacked(&mut self) -> Option<u64> {
        match self {
            Self::Remote(remote) => remote.unacked.take(),
            Self::Local(app) => app.unshown_draw(),
        }
    }

    /// The screen just written shows this workspace, uncovered, where the person sees it
    /// (`Remote::shown_now`, `App::window_presented`).
    pub fn shown_now(&mut self) {
        match self {
            Self::Remote(remote) => remote.shown_now(),
            Self::Local(app) => app.window_presented(),
        }
    }

    /// A look for input after the last presenting found none waiting (`Shown::quiet`).
    pub fn quiet(&mut self, now: Instant) {
        match self {
            Self::Remote(remote) => {
                remote.shown.quiet(now);
                if let Some(state) = remote.state.get_mut() {
                    state.quiet();
                }
            }
            Self::Local(app) => app.view.window_shown.quiet(now),
        }
    }

    /// Whether the window times a dialog of it now (`Shown::timing`).
    pub fn timing(&self) -> bool {
        match self {
            Self::Remote(remote) => {
                remote.shown.timing()
                    || (remote.state.borrow().as_ref()).is_some_and(|state| state.timing())
            }
            Self::Local(app) => app.view.window_shown.timing(),
        }
    }

    /// The input about to be dispatched was read at `at` (`Shown::reading`).
    pub fn reading(&mut self, at: Option<Instant>) {
        match self {
            Self::Remote(remote) => {
                remote.shown.reading(at);
                if let Some(state) = remote.state.get_mut() {
                    state.reading(at);
                }
            }
            Self::Local(app) => app.view.window_shown.reading(at),
        }
    }

    /// A window in this process holds it: a local workspace's dialog goes by the window's
    /// clock, as a remote one's does.
    pub fn timed_by_window(&mut self) {
        if let Self::Local(app) = self {
            app.timed_by_window();
        }
    }

    /// The screen shows none of this workspace now, behind another, covered or resized: no
    /// dialog of it stands there seen.
    pub fn unseen(&mut self) {
        match self {
            Self::Remote(remote) => {
                remote.shown.unseen();
                if let Some(state) = remote.state.get_mut() {
                    state.unseen();
                    if let Some(msg) = state.window.watch_figures() {
                        let _ = remote.conn.send(&msg);
                    }
                }
            }
            Self::Local(app) => app.window_unseen(),
        }
    }

    /// Keeps frame `seq`, presented, to acknowledge with `acknowledge_held`: the highest where
    /// one is kept already.
    pub fn hold(&mut self, seq: u64) {
        let held = match self {
            Self::Remote(remote) => &mut remote.presented,
            Self::Local(app) => &mut app.view.presented,
        };
        *held = (*held).max(Some(seq));
    }

    pub fn acknowledge_held(&mut self) {
        let held = match self {
            Self::Remote(remote) => remote.presented.take(),
            Self::Local(app) => app.view.presented.take(),
        };
        if let Some(seq) = held {
            self.acknowledge(seq);
        }
    }

    /// Acknowledges frame `seq`, presented; of a local workspace, draw `seq`.
    pub fn acknowledge(&mut self, seq: u64) {
        match self {
            Self::Remote(remote) => {
                remote.send(ClientMsg::Ack { seq });
                // A server in this process reads it at its next turn, which may be the next
                // press: a card's wait would start with that press, and refuse it.
                if remote.core.is_some() {
                    remote.next = Some(Instant::now());
                }
            }
            Self::Local(app) => app.presented(seq),
        }
    }

    pub fn as_local(&self) -> Option<&App> {
        match self {
            Self::Local(app) => Some(app),
            Self::Remote(_) => None,
        }
    }

    pub fn as_local_mut(&mut self) -> Option<&mut App> {
        match self {
            Self::Local(app) => Some(app),
            Self::Remote(_) => None,
        }
    }

    /// The workspace's folder.
    pub fn root(&self) -> &Path {
        match self {
            Self::Local(app) => app.workspace.root(),
            Self::Remote(remote) => &remote.root,
        }
    }

    /// What the workspace is called: its folder's name.
    pub fn name(&self) -> String {
        let root = self.root();
        root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    }

    /// A reconnect notice is drawn and handled by the window itself.
    pub(crate) fn waiting_for_echo(&self) -> bool {
        matches!(self, Self::Remote(remote) if remote.notice.is_none())
    }

    /// Input on the workspace bar or a layer can be consumed before it
    /// reaches the workspace. A release still belongs to the opening press.
    pub(crate) fn cancel_compass_open(&mut self) {
        if let Self::Remote(remote) = self {
            remote.pending_compass = None;
        }
    }

    pub(crate) fn before_input(&mut self, event: &Event) {
        if !matches!(
            event,
            Event::Tick
                | Event::Resize(..)
                | Event::Mouse(MouseEvent {
                    kind: MouseKind::Up | MouseKind::Move | MouseKind::Drag,
                    ..
                })
        ) {
            self.cancel_compass_open();
        }
    }

    pub fn handle(&mut self, event: Event) {
        self.before_input(&event);
        match self {
            Self::Local(app) => app.handle_seen(event, Instant::now()),
            Self::Remote(remote) => remote.handle(event),
        }
    }

    pub fn run(&mut self, command: Command) {
        match self {
            Self::Local(app) => app.run(command),
            Self::Remote(remote) => remote.run(command),
        }
    }

    pub fn draw(&self, grid: &mut Grid) {
        match self {
            Self::Local(app) => app.draw(grid),
            Self::Remote(remote) => remote.draw(grid),
        }
    }

    /// Only the bar at the foot, under the layer above the workspaces. The server draws only
    /// the foot while the client says the layer is up, so a remote frame is that already.
    pub fn draw_foot(&self, grid: &mut Grid) {
        match self {
            Self::Local(app) => app.draw_foot(grid),
            Self::Remote(remote) => {
                remote.draw(grid);
                if remote.drawing_state() && remote.notice.is_none() {
                    // The state client just drew its whole workspace. The layer
                    // replaces the cells above the bar, but its paint and the
                    // editor's blinking cursor would still show through.
                    let (from, to) = remote.foot_paint.get();
                    grid.paint.truncate(to);
                    grid.paint.drain(..from.min(grid.paint.len()));
                    remote.foot_paint.set((0, grid.paint.len()));
                    grid.cursor = None;
                    grid.caret = None;
                    grid.cursor_blinks = false;
                    grid.term_cursors.clear();
                }
            }
        }
    }

    /// Takes what came in. Says whether anything changed.
    pub fn poll(&mut self) -> bool {
        match self {
            Self::Local(app) => app.poll(),
            Self::Remote(remote) => remote.poll(),
        }
    }

    /// Answers a request from the folder's socket. Only a local workspace has one: a remote
    /// one's server answers its own.
    pub fn serve(&mut self, request: cellix_agent::Request) {
        if let Self::Local(app) = self {
            app.serve(request);
        }
    }

    pub fn tick_mark(&self) -> u64 {
        match self {
            Self::Local(app) => app.tick_mark(),
            Self::Remote(remote) => remote.tick_mark(),
        }
    }

    pub fn take_printed(&mut self) -> (bool, bool) {
        match self {
            Self::Local(app) => app.take_printed(),
            Self::Remote(remote) => remote.take_printed(),
        }
    }

    pub fn update_deadline(&self) -> Option<Instant> {
        match self {
            Self::Local(app) => app.update_deadline(),
            Self::Remote(remote) => remote.next,
        }
    }

    pub fn soon(&self) -> bool {
        match self {
            Self::Local(app) => app.soon(),
            Self::Remote(remote) => remote.soon(),
        }
    }

    /// The window needs the new status width before it can decide how
    /// many rows to give the workspace. Keep the server's button widths.
    pub fn set_measure(&mut self, measure: Rc<dyn Measure>) {
        match self {
            Self::Local(app) => app.set_measure(measure),
            Self::Remote(remote) => {
                let full = &mut remote.facts.status_items.full;
                if let Some(buttons) =
                    full.checked_sub(App::status_text_room(remote.measure.as_ref()))
                {
                    *full = buttons.saturating_add(App::status_text_room(measure.as_ref()));
                }
                remote.measure = measure;
            }
        }
    }

    /// The window's display, for a remote workspace's server to lay its view out for: its
    /// cell, row height, interface size and tier. A local `App` takes it as a measure.
    pub fn set_display(&mut self, display: &wire::Display) {
        if let Self::Remote(remote) = self {
            let mut display = display.clone();
            (display.cols, display.rows) = remote.size();
            remote.set_display(display);
        }
    }

    /// Lets go of what's being dragged: where it would be dropped isn't known any more.
    pub fn let_go_of_drags(&mut self) {
        match self {
            Self::Local(app) => app.let_go_of_drags(),
            Self::Remote(remote) => remote.let_go_of_drags(),
        }
    }

    /// Whether `let_go_of_drags` does: a server older than 0.41.3 doesn't know the word.
    pub fn lets_go_of_drags(&self) -> bool {
        match self {
            Self::Local(_) => true,
            Self::Remote(remote) => {
                (remote.welcome.as_ref()).is_some_and(|welcome| lets_go_of_drags(&welcome.version))
            }
        }
    }

    pub fn set_window_focused(&mut self, focused: bool) {
        match self {
            Self::Local(app) => app.set_window_focused(focused),
            Self::Remote(remote) => remote.set_focused(focused),
        }
    }

    /// Whether this workspace is shown in Cellix Desktop's window.
    pub fn desktop(&self) -> bool {
        match self {
            Self::Local(app) => app.view.desktop,
            Self::Remote(remote) => remote.desktop,
        }
    }

    pub fn size(&self) -> (u16, u16) {
        match self {
            Self::Local(app) => app.size(),
            Self::Remote(remote) => remote.size(),
        }
    }

    /// A word on the workspace's status bar.
    pub fn say(&self, text: impl Into<String>) {
        match self {
            Self::Local(app) => app.say(text),
            Self::Remote(remote) => remote.said.borrow_mut().push(text.into()),
        }
    }

    /// The verdict belongs on the asking window's own status row.
    pub(crate) fn say_machine(&self, text: impl Into<String>) {
        if let Self::Remote(remote) = self
            && let Some(client) = remote
                .state
                .borrow_mut()
                .as_mut()
                .filter(|c| c.started() && c.replica.minor >= wire::state::MACHINE_SINCE)
        {
            client.window.said = Some(text.into());
        } else {
            self.say(text);
        }
    }

    // What a Space is asked to do in a window of this process, a key, press or paste on it or
    // on the layer above, is the person's own act: in a local workspace it's marked so here
    // (`App::as_person`), as the server marks a window's command.
    pub fn open(&mut self, path: &Path) -> io::Result<()> {
        match self {
            Self::Local(app) => app.as_person(|app| app.open(path)),
            Self::Remote(remote) => {
                let path = path.display().to_string();
                if remote.refused.is_some() {
                    remote.pending_files.push(path);
                } else {
                    remote.command(WireCommand::OpenFile(path));
                }
                Ok(())
            }
        }
    }

    /// The file just opened by name keeps the keyboard, whatever the side pane has.
    pub fn keep_keys_in_file(&mut self) {
        match self {
            Self::Local(app) => app.as_person(|app| app.keep_keys_in_file()),
            Self::Remote(remote) => {
                remote.file_named = true;
                remote.command(WireCommand::KeepKeysInFile);
            }
        }
    }

    /// As an editor for another program (`--wait`), the file it waits on. Only ever local.
    pub fn set_wait_file(&mut self, path: PathBuf) {
        if let Self::Local(app) = self {
            app.wait_on(path);
        }
    }

    /// Whether another program waits on a file here (`App::waits_for_another`).
    pub fn waits_for_another(&self) -> bool {
        matches!(self, Self::Local(app) if app.waits_for_another())
    }

    /// Keys the embedded Desktop window may announce from this snapshot.
    pub fn announcements(&self) -> Option<&[String]> {
        match self {
            Self::Remote(remote) => remote.summary.announce.as_deref(),
            Self::Local(_) => None,
        }
    }

    /// `key` of one of `inbox_items` as its row carries it: a remote's already does.
    pub fn listed_key(&self, key: &str) -> String {
        match self {
            Self::Local(app) => app.listed_key(key),
            Self::Remote(_) => key.to_string(),
        }
    }

    /// Where one of `inbox_items` goes, as its row says it: worked out here, where its tab may
    /// have closed since (`App::listed_target`); a remote's server has already.
    pub fn listed_target(&self, item: &Waiting) -> crate::inbox::Target {
        match self {
            Self::Local(app) => app.listed_target(item),
            Self::Remote(_) => item.target.clone(),
        }
    }

    /// What waits in this workspace.
    pub fn inbox_items(&self) -> &[Waiting] {
        match self {
            Self::Local(app) => &app.inbox.items,
            Self::Remote(remote) => &remote.inbox,
        }
    }

    /// What's new to tell the person since last asked, as its title and whether it waits on
    /// them.
    pub fn take_fresh(&mut self) -> Vec<(String, bool)> {
        match self {
            Self::Local(app) => (app.inbox.take_fresh().into_iter())
                .map(|item| (item.title, item.kind.needs_you()))
                .collect(),
            Self::Remote(remote) => std::mem::take(&mut remote.fresh),
        }
    }

    /// Whether the person has notifications on, as Settings has them.
    pub fn notifies(&self) -> bool {
        match self {
            Self::Local(app) => app.settings.notify != Some(false),
            Self::Remote(remote) => remote.settings.notify != Some(false),
        }
    }

    /// Lets go of what waits under `key`, only while it's the `occurrence` the window showed;
    /// says whether it did. A server before 1.34 is asked by key alone, as it understands.
    pub fn dismiss(&mut self, key: &str, occurrence: u64) -> bool {
        match self {
            Self::Local(app) => app.as_person(|app| app.dismiss_shown(key, occurrence)),
            Self::Remote(remote) => {
                let shown = |item: &Waiting| item.key == key && item.occurrence == occurrence;
                if !remote.inbox.iter().any(shown) {
                    return false;
                }
                remote.inbox.retain(|item| !shown(item));
                remote.command(
                    if remote.server_minor() >= cellix_wire::STOP_CHECKED_SINCE {
                        WireCommand::DismissShown {
                            key: key.to_string(),
                            occurrence,
                        }
                    } else {
                        WireCommand::Dismiss(key.to_string())
                    },
                );
                true
            }
        }
    }

    /// Clear finished, of `shown`, by key and occurrence: how many finished it left here. A
    /// server before 1.34 clears all it has, as it understands, and leaves none.
    pub fn clear_shown(&mut self, shown: &[(String, u64)]) -> usize {
        match self {
            Self::Local(app) => app.as_person(|app| app.clear_shown(shown)),
            Self::Remote(remote) => {
                if remote.server_minor() < cellix_wire::STOP_CHECKED_SINCE {
                    remote.inbox.retain(|item| item.kind.needs_you());
                    remote.command(WireCommand::ClearFinished);
                    return 0;
                }
                let was = |item: &Waiting| {
                    item.clears()
                        && (shown.iter()).any(|(key, occurrence)| {
                            *key == item.key && *occurrence == item.occurrence
                        })
                };
                remote.inbox.retain(|item| !was(item));
                remote.command(WireCommand::ClearShown(shown.to_vec()));
                remote.inbox.iter().filter(|item| item.clears()).count()
            }
        }
    }

    pub fn attend(&mut self, key: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.attend(key)),
            Self::Remote(remote) => remote.command(WireCommand::Attend(key.to_string())),
        }
    }

    /// Allow or Deny pressed on a row of the layer, with what the row was drawn from and how
    /// long the button stood (#172). A workspace here answers at once and gives what came of
    /// it, where it didn't answer; one on a server is sent it, and what came of it comes later
    /// (`take_answer_notes`). Either way the window that pressed shows it, not the bar of the
    /// workspace that answered, which another may be in front of (codex-106 on 6aaa16f3, 6).
    pub fn answer_shown(
        &mut self,
        key: &str,
        occurrence: u64,
        answer: crate::above::Answering,
        ms: u64,
    ) -> Option<&'static str> {
        let crate::above::Answering {
            allow,
            shown,
            whole,
        } = answer;
        match self {
            Self::Local(app) => {
                let outcome =
                    app.as_person(|app| app.answer_shown(key, occurrence, allow, shown, ms, whole));
                crate::above::outcome_words(outcome)
            }
            Self::Remote(remote) => {
                // Off, as a release may ship it, no Allow leaves this window, whatever its
                // server offers (claude-1).
                if allow && !crate::app::row_allows() {
                    return Some(crate::above::NOT_WHOLE);
                }
                // Only what this link's last summary offered, on a link that's live: a button
                // that outlived its link answers nothing, and says so (codex-106 on e5e830bc, 2).
                let offered = (remote.asked.iter()).any(|(k, asked)| {
                    k == key
                        && if allow {
                            asked.allow_once
                        } else {
                            asked.reject_once
                        }
                });
                #[cfg(unix)]
                let connecting = remote.connecting.is_some();
                #[cfg(not(unix))]
                let connecting = false;
                if !offered || remote.ended() || connecting {
                    return Some(crate::above::CHANGED);
                }
                remote.next_press += 1;
                let press = remote.next_press;
                remote.pressed.push(press);
                remote.command(WireCommand::AnswerShown {
                    press,
                    key: key.to_string(),
                    occurrence,
                    allow,
                    shown,
                    ms,
                    whole,
                });
                None
            }
        }
    }

    /// What came of rows' answers sent from here, as it came, and a lost link's word for
    /// those it can't confirm, for the window that pressed to show (#172).
    pub fn take_answer_notes(&mut self) -> Vec<&'static str> {
        match self {
            Self::Local(_) => Vec::new(),
            Self::Remote(remote) => std::mem::take(&mut remote.answer_notes),
        }
    }

    /// Which link to its server the workspace is on: what a row was shown over is shown over
    /// that link alone, and a button drawn before a reconnect is another (#172).
    pub fn link(&self) -> u64 {
        match self {
            Self::Local(_) => 0,
            Self::Remote(remote) => remote.link,
        }
    }

    pub fn answerable(&self, key: &str) -> bool {
        match self {
            Self::Local(app) => app.answerable(key),
            Self::Remote(remote) => remote.answerable.iter().any(|k| k == key),
        }
    }

    /// The request waiting under `key`, as a row of this workspace's may answer it from a
    /// list (#172): from the App itself, or as its server last sent it.
    pub fn asked(&self, key: &str) -> crate::inbox::Asked {
        match self {
            Self::Local(app) => app.list_asked(key),
            Self::Remote(remote) => (remote.asked.iter())
                .find(|(k, _)| k == key)
                .map(|(_, asked)| asked.clone())
                .unwrap_or_default(),
        }
    }

    /// Every workspace's waiting rows, for the bell, on the one in front; none elsewhere.
    pub fn set_inbox_shared(&mut self, rows: Option<Vec<Listed>>) {
        match self {
            Self::Local(app) => app.view.inbox_shared = rows,
            Self::Remote(remote) => remote.chrome.inbox_shared = rows,
        }
    }

    /// The person can't see this workspace's rows from now (#185).
    pub fn rows_unseen(&mut self) {
        match self {
            Self::Local(app) => app.rows_unseen(),
            Self::Remote(remote) => remote.say_covered(true),
        }
    }

    /// They can again, from the frame just presented (#185).
    pub fn rows_seen(&mut self) {
        match self {
            Self::Local(app) => app.rows_seen_again(),
            Self::Remote(remote) => remote.say_covered(false),
        }
    }

    /// Whether this is the workspace on screen.
    pub fn set_in_front(&mut self, front: bool) {
        match self {
            Self::Local(app) => app.view.in_front = front,
            Self::Remote(remote) => {
                if !front {
                    remote.last_press = None;
                    remote.pending_compass = None;
                    remote.answer_clipboard(None);
                }
                remote.chrome.front = front;
            }
        }
    }

    pub fn in_front(&self) -> bool {
        match self {
            Self::Local(app) => app.view.in_front,
            Self::Remote(remote) => remote.chrome.front,
        }
    }

    /// How many workspaces the window has, for the commands that move between them.
    pub fn set_workspaces(&mut self, count: usize) {
        match self {
            Self::Local(app) => app.view.workspaces = count,
            Self::Remote(remote) => remote.chrome.workspaces = count,
        }
    }

    /// The layer above the workspaces, up over this one on a tab, or not.
    pub fn set_above(&self, tab: Option<Tab>) {
        match self {
            Self::Local(app) => app.view.above.set(tab),
            Self::Remote(remote) => remote.chrome.above.set(tab),
        }
    }

    /// The columns of the status bar's row the workspace bar has, at its start and before
    /// the bell.
    pub fn set_status_room(&self, room: (u16, u16)) {
        match self {
            Self::Local(app) => app.view.status_room.set(room),
            Self::Remote(remote) => remote.chrome.room.set(room),
        }
    }

    /// Whether the bar of workspaces has a row of its own under this one's status bar.
    pub fn set_bar_row(&self, own: bool) {
        match self {
            Self::Local(app) => app.view.bar_row.set(own),
            Self::Remote(remote) => remote.chrome.own_row.set(own),
        }
    }

    /// The status bar's paint, as a range of the grid's list, from the last draw.
    pub fn status_paint(&self) -> (usize, usize) {
        match self {
            Self::Local(app) => app.view.status_paint.get(),
            // A state window's own, which its server's frame's range says nothing of (#153).
            Self::Remote(remote) if remote.drawing_state() => remote.foot_paint.get(),
            Self::Remote(remote) => {
                let (from, to) = remote.facts.status_paint;
                (from as usize, to as usize)
            }
        }
    }

    pub fn above_card(&self, index: usize, here: bool) -> Card {
        match self {
            Self::Local(app) => app.above_card(index, here),
            Self::Remote(remote) => Card::open(
                crate::above::Open {
                    root: &remote.root,
                    rows: remote.agent_rows(),
                    tile: remote.tile_state(),
                    branch: remote.summary.branch.as_deref(),
                    compass: &remote.compass,
                    stopped: remote.summary.stopped as usize,
                    // The part of the server's Stop token that's always known: the same as
                    // a window in its process reads (`App::stop_ends`).
                    stops: (remote.summary.quit.stop.as_deref())
                        .and_then(|token| token.trim_start_matches('?').get(..16))
                        .map(String::from),
                },
                index,
                here,
            ),
        }
    }

    pub fn agent_rows(&self) -> Vec<Row> {
        match self {
            Self::Local(app) => app.agent_rows(),
            Self::Remote(remote) => remote.agent_rows(),
        }
    }

    pub fn agents_rail(&self) -> u16 {
        match self {
            Self::Local(app) => app.agents_rail(),
            Self::Remote(remote) => remote
                .of_state(|state| state.window.agents_rail())
                .unwrap_or(remote.facts.agents_rail),
        }
    }

    pub fn agents_layout(&self) -> bool {
        match self {
            Self::Local(app) => app.agents_layout(),
            Self::Remote(remote) => {
                remote.notice.is_none()
                    && remote
                        .of_state(|state| state.window.agents_layout())
                        .unwrap_or(remote.facts.agents_layout)
            }
        }
    }

    pub fn rail_width(&self) -> u16 {
        match self {
            Self::Local(app) => app.rail_width(),
            Self::Remote(remote) => remote.facts.rail_width,
        }
    }

    pub fn layout_session_active(&self, id: &str) -> bool {
        match self {
            Self::Local(app) => app.layout_session_active(id),
            Self::Remote(remote) => remote
                .of_state(|state| state.window.agent_in_front(&state.replica, id))
                .unwrap_or_else(|| remote.facts.layout_session.as_deref() == Some(id)),
        }
    }

    /// The branch, and whether git has changes, for the Agents layout's column.
    pub fn layout_branch(&self) -> (&str, bool) {
        match self {
            Self::Local(app) => app.layout_branch(),
            Self::Remote(remote) => (
                remote.summary.branch.as_deref().unwrap_or_default(),
                // The summary's is what Source Control last read; a state window has the count
                // its header shows.
                remote
                    .of_state(|state| state.replica.shell.changed_files > 0)
                    .unwrap_or(remote.summary.changes),
            ),
        }
    }

    pub fn stopped_count(&self) -> usize {
        match self {
            Self::Local(app) => app.stopped_count(),
            Self::Remote(remote) => remote.summary.stopped as usize,
        }
    }

    /// Whether the workspace asks a question every window shows.
    pub fn asking(&self) -> bool {
        match self {
            Self::Local(app) => app.asking(),
            Self::Remote(remote) => remote.quitting || remote.summary.asking,
        }
    }

    /// Starts again what stopped with the machine, and says how many.
    pub fn revive_all(&mut self) -> usize {
        match self {
            Self::Local(app) => app.as_person(|app| app.revive_all()),
            Self::Remote(remote) => {
                let count = remote.summary.stopped as usize;
                remote.command(WireCommand::ReviveAll);
                count
            }
        }
    }

    pub(crate) fn showing_server_notice(&self) -> bool {
        matches!(self, Self::Remote(remote) if remote.notice.is_some())
    }

    pub fn status_tail(&self) -> Option<u16> {
        match self {
            Self::Local(app) => app.status_tail(),
            Self::Remote(remote) => remote.status_items().and_then(|items| items.tail),
        }
    }

    /// Where the words before the bar's items at its right end must end, in columns, where
    /// those items are placed by pixels: None from a server, which says where they start in
    /// cells.
    pub fn status_words_end(&self) -> Option<f32> {
        match self {
            Self::Local(app) => app.end_items().map(|e| e.words_end),
            Self::Remote(remote) => remote.status_words_end(),
        }
    }

    pub fn status_full_room(&self) -> u16 {
        match self {
            Self::Local(app) => app.status_full_room(),
            Self::Remote(remote) => remote.status_items().map_or(0, |items| items.full),
        }
    }

    pub(crate) fn state_sign(&self) -> Option<(u16, u16)> {
        let Self::Remote(remote) = self else {
            return None;
        };
        remote.state.borrow().as_ref()?.window.foot_spots().sign
    }

    /// The terminal alone draws the layer. State servers from 1.107 own
    /// its reader, older servers leave the local Watch to the window.
    pub(crate) fn machine_client(&mut self) -> Option<&mut state::Client> {
        let Self::Remote(remote) = self else {
            return None;
        };
        remote
            .state
            .get_mut()
            .as_mut()
            .filter(|c| c.started() && c.replica.minor >= wire::state::MACHINE_SINCE)
    }

    pub(crate) fn watch_machine(&mut self, opening: u64) {
        let Some(client) = self.machine_client() else {
            return;
        };
        let out = client.watch_machine(opening);
        if let Self::Remote(remote) = self {
            remote.state_out(out);
        }
    }

    pub(crate) fn machine_press(&mut self, press: wire::machine::Press) {
        let Some(client) = self.machine_client() else {
            return;
        };
        let out = client.window.act_on(
            &client.replica,
            wire::state::SHELL,
            wire::state::Action::Machine(press),
        );
        if let Self::Remote(remote) = self {
            remote.state_out(out);
        }
    }

    pub fn status_bell(&self) -> Option<(u16, u16)> {
        match self {
            Self::Local(app) => app.status_bell(),
            Self::Remote(remote) => remote.status_items().and_then(|items| items.bell),
        }
    }

    pub fn status_workspaces(&self) -> Option<(u16, u16)> {
        match self {
            Self::Local(app) => app.status_workspaces(),
            Self::Remote(remote) => remote.status_items().and_then(|items| items.workspaces),
        }
    }

    pub fn status_compass(&self) -> Option<(u16, u16)> {
        match self {
            Self::Local(app) => app.status_compass(),
            Self::Remote(remote) => remote.status_items().and_then(|items| items.compass),
        }
    }

    /// The command a key is bound to, for what the window does itself.
    pub fn command_for(&self, key: KeyEvent) -> Option<Command> {
        match self {
            Self::Local(app) => app.command_for(key),
            Self::Remote(remote) => remote.keys.command(key),
        }
    }

    pub fn overlay_is_open(&self) -> bool {
        match self {
            Self::Local(app) => app.overlay_is_open(),
            Self::Remote(remote) => {
                let state = remote.state.borrow();
                let over = (state.as_ref()).map_or(remote.facts.overlay_open, |state| {
                    state.window.overlay_is_open(&state.replica)
                });
                remote.notice.is_some() || over
            }
        }
    }

    /// What the workspace asked of the window: another folder, the layer, the next one.
    pub fn take_workspace_request(&mut self) -> Option<WorkspaceRequest> {
        match self {
            Self::Local(app) => app.workspace_request.take(),
            Self::Remote(remote) => remote.requests.pop_front(),
        }
    }

    pub fn schedule_brief(&mut self, revision: String, ids: Vec<String>) {
        match self {
            Self::Local(app) => app.as_person(|app| app.schedule_brief(revision, ids)),
            Self::Remote(remote) => {
                remote.command(WireCommand::ScheduleBrief { revision, ids });
            }
        }
    }

    /// Starts an agent in the side pane, by its command.
    pub fn open_agent(&mut self, program: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.open_agent(program)),
            Self::Remote(remote) => remote.command(WireCommand::StartAgent(program.to_string())),
        }
    }

    /// Folds a lead's helpers away under it in the lists, or shows them again.
    pub fn fold_agent(&mut self, id: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.fold_agent(id)),
            Self::Remote(remote) => remote.command(WireCommand::FoldAgent(id.to_string())),
        }
    }

    pub fn look_at_agent(&mut self, id: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.look_at_agent(id)),
            Self::Remote(remote) => remote.command(WireCommand::LookAtAgent(id.to_string())),
        }
    }

    pub fn open_project_compass(&mut self, root: PathBuf, preview: bool) {
        match self {
            Self::Local(app) => app.as_person(|app| app.open_project_compass(root)),
            Self::Remote(remote) => {
                remote.pending_compass = Some(CompassOpen { root, preview });
                remote.open_pending_compass(false);
            }
        }
    }

    /// When the person last looked at each tracked project, with all of them marked as
    /// looked at now (`App::compass_looked`).
    pub fn compass_looked(&mut self) -> HashMap<PathBuf, Option<u64>> {
        match self {
            Self::Local(app) => app.compass_looked(),
            Self::Remote(remote) => remote.compass_looked(),
        }
    }

    /// A press on All projects that's Compass's, not the layer's.
    pub fn use_compass_hit(&mut self, hit: crate::compass_view::Hit) {
        match self {
            Self::Local(app) => app.as_person(|app| app.use_compass_hit(hit)),
            Self::Remote(remote) => remote.compass_hit(hit),
        }
    }

    /// The pointer went where this workspace isn't drawn.
    pub fn unpoint(&mut self) {
        match self {
            Self::Local(app) => app.as_person(|app| app.unpoint()),
            Self::Remote(remote) => remote.command(WireCommand::Unpoint),
        }
    }

    pub fn request_desktop_quit(&mut self, keep: bool) -> bool {
        match self {
            // The chord carries no token: a Stop is asked about here unless nothing would end.
            Self::Local(app) => app.as_person(|app| app.request_desktop_quit(keep, None)),
            Self::Remote(remote) => {
                remote.command(if keep {
                    WireCommand::KeepRunning
                } else {
                    WireCommand::RequestQuit
                });
                true
            }
        }
    }

    pub fn cancel_desktop_quit(&mut self) {
        if let Self::Local(app) = self {
            app.cancel_desktop_quit();
        }
    }

    /// Desktop's quit: whether the sessions can be kept, whether anything runs, whether a
    /// file is unsaved.
    pub fn desktop_work(&self) -> (bool, bool, bool) {
        match self {
            Self::Local(app) => app.desktop_work(),
            Self::Remote(remote) => {
                let quit = &remote.summary.quit;
                (quit.can_keep, quit.has_jobs, quit.dirty)
            }
        }
    }

    /// Quitting this workspace closes it alone, from its tile.
    pub fn set_closing_workspace(&mut self, closing: bool) {
        match self {
            Self::Local(app) => app.closing_workspace = closing,
            Self::Remote(remote) => remote.closing = closing,
        }
    }

    pub fn theme(&self) -> &Theme {
        match self {
            Self::Local(app) => app.theme(),
            Self::Remote(remote) => &remote.theme,
        }
    }

    pub fn background(&self) -> Style {
        self.theme().text
    }

    pub fn measure(&self) -> Rc<dyn Measure> {
        match self {
            Self::Local(app) => app.measure(),
            Self::Remote(remote) => remote.measure.clone(),
        }
    }

    pub fn compass(&self) -> &Compass {
        match self {
            Self::Local(app) => app.compass(),
            Self::Remote(remote) => &remote.compass,
        }
    }

    /// Whether something in the side pane may write at any moment.
    pub fn has_session(&self) -> bool {
        match self {
            Self::Local(app) => app.has_session(),
            Self::Remote(remote) => remote.summary.quit.has_jobs,
        }
    }

    /// Whether the workspace has quit, and goes from the window.
    pub fn quit(&self) -> bool {
        match self {
            Self::Local(app) => app.quit,
            Self::Remote(remote) => remote.quit,
        }
    }

    /// Keeps what the workspace must for next time: comments, tabs and unsaved edits. A
    /// remote workspace's server keeps its own, so leaving it only says this window went.
    pub fn finish(&mut self) -> io::Result<()> {
        match self {
            Self::Local(app) => app.finish(),
            Self::Remote(remote) => remote.detach(),
        }
    }

    /// Lets go of the IDE's lock, before the process ends.
    pub fn close_ide(&mut self) {
        if let Self::Local(app) = self {
            drop(app.ide.take());
        }
    }

    pub fn place_keys(&mut self) {
        if let Self::Local(app) = self {
            app.place_keys();
        }
    }

    pub fn tell_keys(&mut self) {
        match self {
            Self::Local(app) => app.tell_keys(),
            // The server places and tells the keys as the window says it's in front.
            Self::Remote(remote) => remote.send_chrome(),
        }
    }

    pub fn tile_state(&self) -> TileState {
        match self {
            Self::Local(app) => app.tile_state(),
            Self::Remote(remote) => remote.tile_state(),
        }
    }

    pub fn context_percent(&self) -> Option<u8> {
        match self {
            Self::Local(app) => app.context_percent(),
            Self::Remote(remote) => remote.summary.context,
        }
    }

    pub fn take_desktop_settings(&mut self) -> bool {
        match self {
            Self::Local(app) => app.take_desktop_settings(),
            Self::Remote(remote) => remote.change.open_settings.take() == Some(true),
        }
    }

    pub fn take_smooth_change(&mut self) -> Option<bool> {
        match self {
            Self::Local(app) => app.take_smooth_change(),
            Self::Remote(remote) => remote.change.smooth.take(),
        }
    }

    pub fn take_interface_size_change(&mut self) -> Option<u16> {
        match self {
            Self::Local(app) => app.take_interface_size_change(),
            Self::Remote(remote) => remote.change.interface_size.take(),
        }
    }

    pub fn take_font_change(&mut self) -> Option<cellix_render::CodeFont> {
        match self {
            Self::Local(app) => app.take_font_change(),
            Self::Remote(remote) => remote.change.font.take(),
        }
    }

    pub fn take_row_height_change(&mut self) -> Option<f32> {
        match self {
            Self::Local(app) => app.take_row_height_change(),
            Self::Remote(remote) => remote.change.rows_tall.take(),
        }
    }

    /// What's still to come in for what's on screen (`App::settling`).
    pub fn settling(&self) -> Vec<String> {
        match self {
            Self::Local(app) => app.settling().into_iter().map(String::from).collect(),
            Self::Remote(remote) => remote.facts.settling.clone(),
        }
    }

    pub fn blink_shown(&self) -> bool {
        match self {
            Self::Local(app) => app.blink_shown(),
            Self::Remote(remote) => remote.blink.shown(),
        }
    }

    pub fn next_blink(&self, grid: &Grid) -> Option<Instant> {
        match self {
            Self::Local(app) => app.next_blink(grid),
            Self::Remote(remote) => remote.next_blink(grid),
        }
    }

    /// The region the wheel just moved, and by how many rows.
    pub fn take_scroll(&mut self) -> Option<(Rect, i32)> {
        match self {
            Self::Local(app) => app.take_scroll(),
            Self::Remote(remote) => remote.scroll.take(),
        }
    }

    /// Text for the person's clipboard, for the terminal to take (OSC 52).
    pub fn take_clipboard(&mut self) -> Option<String> {
        match self {
            Self::Local(app) => app.view.outgoing_clipboard.take(),
            Self::Remote(remote) => remote.clipboard.take(),
        }
    }

    /// When this workspace's state window wants drawing again by itself: its question's
    /// button refused for coming too soon can be pressed then.
    pub fn state_wake(&self) -> Option<Instant> {
        match self {
            Self::Remote(remote) => (remote.state.borrow().as_ref()).and_then(state::Client::wake),
            Self::Local(_) => None,
        }
    }

    /// What goes to the terminal as it is: kitty's file transfer, a clipboard read.
    pub fn take_terminal(&mut self) -> Vec<String> {
        match self {
            Self::Local(app) => std::mem::take(&mut app.view.outgoing_terminal),
            Self::Remote(remote) => std::mem::take(&mut remote.terminal),
        }
    }

    /// The pointer's shape for what's under it.
    pub fn pointer(&self) -> &'static str {
        match self {
            Self::Local(app) => app.pointer(),
            Self::Remote(remote) => remote.pointer.css(),
        }
    }

    /// Whether a kitty file transfer is under way, so the loop reads its answers.
    pub fn transfer_waiting(&self) -> bool {
        match self {
            Self::Local(app) => app.transfer_waiting(),
            Self::Remote(remote) => remote.transfer_waiting(),
        }
    }

    /// A kitty OSC 5113 message from the terminal.
    pub fn transfer_message(&mut self, body: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.transfer_message(body)),
            Self::Remote(remote) => remote.send(ClientMsg::Transfer(body.to_string())),
        }
    }

    /// Whether the terminal hands over its clipboard's picture when asked.
    pub fn set_terminal_clipboard(&mut self, on: bool) {
        match self {
            Self::Local(app) => app.view.terminal_clipboard = on,
            Self::Remote(remote) => remote.terminal_clipboard = on,
        }
    }

    /// Whether Paste from Clipboard asked the terminal for its picture.
    pub fn asking_clipboard(&self) -> bool {
        match self {
            Self::Local(app) => app.asking_clipboard(),
            Self::Remote(remote) => remote.asking_clipboard(),
        }
    }

    /// The terminal said what its clipboard holds: the read of a picture to ask for, if any.
    pub fn clipboard_answered(&mut self, types: &[String]) -> Option<String> {
        match self {
            Self::Local(app) => app.clipboard_answered(types),
            Self::Remote(remote) => remote.clipboard_answered(types),
        }
    }

    pub fn clipboard_refused(&mut self) {
        match self {
            Self::Local(app) => app.as_person(|app| app.clipboard_refused()),
            Self::Remote(remote) => remote.answer_clipboard(None),
        }
    }

    /// Files copied on the terminal's machine, by their paths there.
    pub fn paste_copied_files(&mut self, paths: Vec<String>) {
        match self {
            Self::Local(app) => app.as_person(|app| app.paste_copied_files(paths)),
            Self::Remote(remote) => remote.send(ClientMsg::Paste(wire::Paste::Paths(paths))),
        }
    }

    pub fn paste_picture(&mut self, bytes: &[u8], mime: &str) {
        match self {
            Self::Local(app) => app.as_person(|app| app.paste_picture(bytes, mime)),
            Self::Remote(remote) => remote.paste_picture(bytes, mime),
        }
    }

    /// The window was left: saving on focus change saves now.
    pub fn window_left(&mut self) {
        // The server already took this action with set_window_focused.
        if let Self::Local(app) = self {
            app.window_left();
        }
    }

    /// The window is back: what another Cellix may have changed is looked at.
    pub fn window_returned(&mut self) {
        if let Self::Local(app) = self {
            app.window_returned();
        }
    }

    /// The terminal's colours, as it said them: light or dark, and its background.
    pub fn follow_look(&mut self, light: bool, background: (u8, u8, u8)) {
        match self {
            Self::Local(app) => {
                if app.view.desktop {
                    app.use_desktop("auto".into());
                }
                app.follow_terminal_theme(Some(light));
                app.match_terminal_background(Some(background));
            }
            Self::Remote(remote) => remote.follow_look(light, background),
        }
    }
}

/// What a window shows over a workspace whose server it can't use (docs/plans/
/// server-client.md §4.7, §3.4): one of another major, older or newer, or one that stopped.
/// What a client says while the workspace's server it started takes a moment.
pub const STARTING: &str = "Starting the workspace server…";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Version {
        version: String,
        older: bool,
    },
    Stopped(String),
    Connecting,
    /// Reconnecting, to a server that was started and is taking a moment.
    Starting,
}

impl Notice {
    fn title(&self) -> String {
        match self {
            Self::Version { version, .. } => format!(
                "Workspace Cellix {version} · Window Cellix {}",
                env!("CARGO_PKG_VERSION")
            ),
            Self::Connecting => "Reconnecting to the workspace".into(),
            Self::Starting => STARTING.into(),
            Self::Stopped(_) => "The workspace's server stopped".to_string(),
        }
    }

    fn detail(&self) -> String {
        match self {
            Self::Connecting => "Waiting for a fresh view. Typing is paused.".into(),
            Self::Starting => {
                "It takes a moment after an update or on a busy machine. Typing is paused.".into()
            }
            Self::Version { older, .. } => format!(
                "The server protocol is {} than this one. Restart to use this window’s version. Agents keep running.",
                if *older { "older" } else { "newer" }
            ),
            Self::Stopped(why) => format!("{why}. Restart to recover. Agents keep running."),
        }
    }

    fn button(&self) -> &'static str {
        match self {
            Self::Version { .. } => "Restart Workspace",
            Self::Stopped(_) => "Restart Workspace",
            Self::Connecting | Self::Starting => "",
        }
    }
}

const RESTARTED: &str = "Restarted the workspace server";

/// The widest a notice is, as a dialog.
const NOTICE_WIDTH: u16 = 64;

#[derive(Clone, Copy)]
struct NoticeButton {
    at: (u16, u16),
    across: u16,
    raise: f32,
}

impl NoticeButton {
    fn hit(self, mouse: &MouseEvent) -> bool {
        cellix_render::on_large_button(
            self.at,
            self.across,
            (mouse.fine_x, mouse.fine_y + self.raise),
        )
    }
}

/// Only the targets that fit on the last drawing. A resize invalidates all three.
#[derive(Clone, Copy, Default)]
struct NoticeActions {
    restart: Option<NoticeButton>,
    log: Option<NoticeButton>,
    status: Option<(u16, f32, f32)>,
}

/// The button that quits, at the bar's end while a notice stands (#158): its cell, its chip
/// and line where the bar's items are placed by pixels, and where the bar's words end before
/// it.
#[derive(Clone, Copy)]
struct NoticeQuit {
    cell: Rect,
    placed: Option<((f32, f32), f32)>,
    words_end: Option<f32>,
}

/// What the window says of itself to a workspace's server: its bar and the layer.
#[derive(Default)]
struct Chrome {
    room: Cell<(u16, u16)>,
    /// The bar has a row of its own under the status bar.
    own_row: Cell<bool>,
    above: Cell<Option<Tab>>,
    workspaces: usize,
    inbox_shared: Option<Vec<Listed>>,
    front: bool,
    /// What was last sent, so the same is never sent twice.
    sent: Option<(Instant, wire::Chrome)>,
}

/// The caret's blink, kept by the window on its own clock: the server draws the caret
/// shown, and the window turns it as the terminal loop always has between frames.
struct Blink {
    /// Whether the window keeps the blink's time at all: the tour holds it still.
    live: bool,
    focused: bool,
    since: Cell<Instant>,
    /// Where the caret and any program's cursor were drawn, so a move starts it over.
    place: Cell<u64>,
}

/// The blink's half, as `App`'s.
const BLINK: Duration = Duration::from_millis(500);

impl Blink {
    fn shown(&self) -> bool {
        if !self.live || !self.focused {
            return true;
        }
        let into = Instant::now().saturating_duration_since(self.since.get());
        (into.as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }

    fn restart(&self) {
        self.since.set(Instant::now());
    }
}

#[derive(Clone, Copy)]
enum PictureRead {
    Server(u32),
    Comment(u64),
}

/// What All projects offered. A tracked row that disappeared must never
/// turn into the read-only preview offered for an untracked workspace.
struct CompassOpen {
    root: PathBuf,
    preview: bool,
}

/// A workspace held by its server: the connection, the grid its frames make, and what it
/// last said of itself.
pub struct Remote {
    conn: ClientConn,
    /// What it last told the server of whether the person can see it, on this connection
    /// (`ClientMsg::Covered`, #185).
    covered_said: Option<bool>,
    /// Identical wheel events in this read of the terminal. Flushed before
    /// any other message and before the next poll, without a timer.
    wheel: Option<(MouseEvent, u8)>,
    root: PathBuf,
    /// The grid as the last frame left it, the server's for this window, field for field.
    grid: Grid,
    /// The number of the frame `grid` is, for the next frame's base.
    seq: u64,
    /// The last frame taken in and not yet presented: acknowledged once it is (`presented`),
    /// so the server counts what this window shows, not what it has taken in (Codex's batch 8
    /// review, 3).
    unacked: Option<u64>,
    /// The last frame presented while input waited (`Space::hold`): of this link alone, as the
    /// next numbers its frames anew.
    presented: Option<u64>,
    /// The dialog placement the last frame taken in draws (`Frame::dialog`).
    frame_dialog: Option<u64>,
    /// The dialog placement on the screen, and since when it has stood there seen: from its
    /// first presenting where nothing covers it, and none once it's behind, covered or the
    /// window resized. Each input says how long, by this clock (`ClientMsg::Seen`).
    shown: crate::shown::Shown<u64>,
    held: wire::ledger::Held,
    summary: wire::Summary,
    facts: wire::ViewFacts,
    display: wire::Display,
    welcome: Option<wire::Welcome>,
    refused: Option<wire::Refused>,
    bye: Option<wire::ByeReason>,
    /// The window's own: what its bar and layer are drawn with.
    measure: Rc<dyn Measure>,
    theme: Theme,
    settings: crate::settings::Settings,
    keys: crate::keys::Bindings,
    compass: Compass,
    desktop: bool,
    /// The summary's, as the window's own types.
    inbox: Vec<Waiting>,
    answerable: Vec<String>,
    /// Each row's request, by its key, as the server sent it to a window that answers from
    /// its list (#172).
    asked: Vec<(String, crate::inbox::Asked)>,
    /// The link to the server it's on, counted up at each reconnect (#172).
    link: u64,
    /// Rows' answers sent on this link whose outcome hasn't come, by the press's number.
    pressed: Vec<u64>,
    /// What came of them, and a lost link's word, for the window to show (`take_answer_notes`).
    answer_notes: Vec<&'static str>,
    next_press: u64,
    fresh: Vec<(String, bool)>,
    requests: VecDeque<WorkspaceRequest>,
    said: RefCell<Vec<String>>,
    chrome: Chrome,
    blink: Blink,
    /// The window drawn from the workspace's data, once the server started the state route
    /// (#115). Until then, and without it, the window shows the server's frames.
    state: RefCell<Option<state::Client>>,
    /// A file was named as it opened, until its state window is made.
    file_named: bool,
    /// Where the state window stood on the connection before, for this one's state window to
    /// stand there once its server starts the route.
    kept: Option<state::Kept>,
    /// The state route spoke something this window can't read: it connects again on frames.
    frames_only: bool,
    /// A state window's status row's paint, in the grid it was last drawn into (#153).
    foot_paint: Cell<(usize, usize)>,
    /// What came for the terminal.
    clipboard: Option<String>,
    terminal: Vec<String>,
    pointer: wire::Pointer,
    change: wire::DisplayChange,
    scroll: Option<(Rect, i32)>,
    /// When the person last pressed a key or button here. Clipboard reads
    /// without a paste's password are for a picture just requested in this view.
    last_press: Option<Instant>,
    /// A button went down here and hasn't come up here.
    holds_button: bool,
    terminal_clipboard: bool,
    /// A read of the clipboard the server asked for, and when.
    reading: Option<(PictureRead, Instant)>,
    /// Something came that changes what's drawn, since the loop asked.
    changed: bool,
    closing: bool,
    /// The server this window asked for by its identity, if it did.
    runtime: Option<String>,
    /// The one attempt in flight. A slow launch must leave the other workspaces usable.
    #[cfg(unix)]
    connecting: Option<std::sync::mpsc::Receiver<io::Result<crate::server::Reached>>>,
    /// Set by a reconnect whose server is taking a moment to start.
    starting: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Files requested by the command line before a version refusal was resolved.
    pending_files: Vec<String>,
    /// All Projects can open a workspace before the first snapshot or
    /// frame tells this client which route it is drawing.
    pending_compass: Option<CompassOpen>,
    /// What the window shows over the workspace while it can't reach its server.
    notice: Option<Notice>,
    notice_actions: Cell<NoticeActions>,
    /// Read only on request, while the workspace is stopped.
    notice_log: Option<Vec<String>>,
    /// Whether the pointer is on Quit at the bar's end while a notice stands.
    notice_quit_hover: bool,
    /// The server was started again once on its own after it stopped; a second stop asks.
    restarted: bool,
    /// That it was is still to be said, in a window drawn from data.
    say_restarted: bool,
    /// The version the window said it differs from, said once.
    told_version: bool,
    /// Quit was asked here, and the summary's quit says how it went.
    quitting: bool,
    quit: bool,
    /// The server's turn, where it runs in this process (`CELLIX_SERVER=inproc`): taken
    /// before what it sent is read, so a key's frame is there in the same poll.
    core: Option<Rc<RefCell<crate::server::Core>>>,
    tick: bool,
    /// When the server in this process wants its next turn at the latest.
    next: Option<Instant>,
}

/// How long a read of the clipboard the server asked for may wait for the terminal.
const READ_WAIT: Duration = Duration::from_secs(5);

impl Remote {
    /// A workspace held by `core` in this process, through the real encoder and decoder
    /// (`CELLIX_SERVER=inproc`): what the terminal client does over the socket, without
    /// one.
    pub fn in_process(
        core: Rc<RefCell<crate::server::Core>>,
        display: &wire::Display,
    ) -> io::Result<Remote> {
        let (server, client) = wire::Pipe::pair();
        let root = core.borrow().app().workspace.root().to_path_buf();
        let mut remote = Remote::over(client, root, display.clone(), None);
        // The server reads the hello as it takes the connection, and answers it.
        core.borrow_mut().connect(server)?;
        remote.core = Some(core);
        remote.poll();
        match (&remote.welcome, &remote.refused) {
            (Some(_), _) => Ok(remote),
            (None, Some(refused)) => Err(io::Error::other(format!(
                "the workspace's server refused this window: {:?}",
                refused.reason
            ))),
            (None, None) => Err(io::Error::other("the workspace's server didn't answer")),
        }
    }

    /// A workspace over `conn`, which has said nothing yet: says hello, at the window's
    /// display.
    pub fn over(
        conn: ClientConn,
        root: PathBuf,
        display: wire::Display,
        runtime: Option<&str>,
    ) -> Remote {
        let mut remote = Remote::over_unsaid(
            conn,
            crate::settings::Settings::load(&root),
            root,
            display.clone(),
        );
        remote.runtime = runtime.map(str::to_string);
        remote.send(hello(display, runtime, &remote.settings, state_offered()));
        remote
    }

    /// The same, where the hello has been said already.
    fn over_unsaid(
        conn: ClientConn,
        settings: crate::settings::Settings,
        root: PathBuf,
        display: wire::Display,
    ) -> Remote {
        let measure = measure_for(&display);
        let keys = crate::keys::Bindings::new(&settings.keybindings);
        let desktop = display.theme.is_some();
        let theme = look(
            settings.theme.as_deref(),
            display.light,
            display.background.map(|c| (c.0, c.1, c.2)),
            desktop,
        );
        Remote {
            conn,
            covered_said: None,
            wheel: None,
            unacked: None,
            presented: None,
            frame_dialog: None,
            shown: crate::shown::Shown::default(),
            grid: Grid::new(display.cols, display.rows, theme.activity),
            seq: 0,
            held: wire::ledger::Held::new(),
            summary: wire::Summary::default(),
            facts: wire::ViewFacts::default(),
            welcome: None,
            refused: None,
            bye: None,
            measure,
            theme,
            keys,
            compass: Compass::load(),
            desktop,
            inbox: Vec::new(),
            answerable: Vec::new(),
            asked: Vec::new(),
            link: 0,
            pressed: Vec::new(),
            answer_notes: Vec::new(),
            next_press: 0,
            fresh: Vec::new(),
            requests: VecDeque::new(),
            said: RefCell::default(),
            chrome: Chrome::default(),
            blink: Blink {
                live: std::env::var("CELLIX_CURSOR_BLINK").as_deref() != Ok("0"),
                focused: true,
                since: Cell::new(Instant::now()),
                place: Cell::new(0),
            },
            settings,
            state: RefCell::new(None),
            file_named: false,
            kept: None,
            frames_only: false,
            foot_paint: Cell::new((0, 0)),
            clipboard: None,
            terminal: Vec::new(),
            pointer: wire::Pointer::Default,
            change: wire::DisplayChange::default(),
            scroll: None,
            last_press: None,
            holds_button: false,
            terminal_clipboard: false,
            reading: None,
            changed: true,
            closing: false,
            quitting: false,
            quit: false,
            core: None,
            tick: false,
            next: None,
            runtime: None,
            #[cfg(unix)]
            connecting: None,
            starting: Default::default(),
            pending_files: Vec::new(),
            pending_compass: None,
            notice: None,
            notice_actions: Cell::default(),
            notice_log: None,
            notice_quit_hover: false,
            restarted: false,
            say_restarted: false,
            told_version: false,
            root,
            display,
        }
    }

    /// Use the socket opened during terminal setup when possible. A broker
    /// from a previous version still goes through reach's upgrade path.
    /// A server that takes a moment to start says so on the terminal's screen, which has
    /// nothing on it until the workspace draws, and the line goes as the workspace takes it.
    #[cfg(unix)]
    pub(crate) fn opening(
        root: &Path,
        display: &wire::Display,
        preparing: Option<crate::server::Preparing>,
    ) -> io::Result<Remote> {
        use std::io::Write;
        let said = Cell::new(false);
        let say = || {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b[H\x1b[2K{STARTING}");
            let _ = out.flush();
            said.set(true);
        };
        let opened = Self::open_saying(root, display, preparing, say);
        if said.get() {
            let mut out = io::stdout();
            let _ = write!(out, "\x1b[H\x1b[2K");
            let _ = out.flush();
        }
        opened
    }

    #[cfg(unix)]
    fn open_saying(
        root: &Path,
        display: &wire::Display,
        preparing: Option<crate::server::Preparing>,
        starting: impl FnMut(),
    ) -> io::Result<Remote> {
        if let Some(preparing) = preparing {
            let mut said = Vec::new();
            let settings = crate::settings::Settings::load(root);
            wire::write(
                &mut said,
                &hello(display.clone(), None, &settings, state_offered()),
                false,
            )?;
            if let Some(reached) = preparing.finish(root, &said) {
                return Self::from_answer(root, display, None, reached, settings);
            }
        }
        Self::connect_saying(root, display, None, starting)
    }

    /// The folder's server, over its socket: the one that runs, else one started apart from
    /// this window (`server::reach`), calling `starting` once if that one takes a moment. With
    /// `runtime`, that server only, never another.
    #[cfg(unix)]
    fn connect_saying(
        root: &Path,
        display: &wire::Display,
        runtime: Option<&str>,
        starting: impl FnMut(),
    ) -> io::Result<Remote> {
        let mut said = Vec::new();
        let settings = crate::settings::Settings::load(root);
        wire::write(
            &mut said,
            &hello(display.clone(), runtime, &settings, state_offered()),
            false,
        )?;
        let reached = crate::server::reach_saying(root, &said, runtime, starting)?;
        Self::from_answer(root, display, runtime, reached, settings)
    }

    #[cfg(unix)]
    fn from_answer(
        root: &Path,
        display: &wire::Display,
        runtime: Option<&str>,
        reached: crate::server::Reached,
        settings: crate::settings::Settings,
    ) -> io::Result<Remote> {
        let reader = reached.socket.try_clone()?;
        let conn: ClientConn = Box::new(wire::Stream::<ClientMsg, ServerMsg>::waking(
            reader,
            reached.socket,
            wire::StreamOptions::default(),
            crate::wake::poke,
        ));
        let mut remote = Remote::over_unsaid(conn, settings, root.to_path_buf(), display.clone());
        remote.runtime = runtime.map(str::to_string);
        remote.take(reached.said);
        Ok(remote)
    }

    /// Tells the server whether the person can see this window, once each change (#185). A
    /// server before 1.44, or one not yet welcoming, has no such word: nothing is said, nor
    /// kept as said, so the next that knows it is told (codex-106 on a4eb92de).
    fn say_covered(&mut self, covered: bool) {
        if self.server_minor() < wire::COVERED_SINCE {
            return;
        }
        if self.covered_said != Some(covered) {
            self.covered_said = Some(covered);
            let _ = self.conn.send(&ClientMsg::Covered(covered));
        }
    }

    fn flush_wheel(&mut self) {
        if let Some((mouse, steps)) = self.wheel.take() {
            // A window drawn from data scrolls itself, as it takes every other input.
            let Some(msg) = self.state_input(ClientMsg::Input(mouse_out(mouse, steps))) else {
                return;
            };
            let _ = self.conn.send(&msg);
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseKind::Left | MouseKind::Middle | MouseKind::Right => self.holds_button = true,
            MouseKind::Up => self.holds_button = false,
            _ => {}
        }
        if self.foot_press(&mouse) {
            return;
        }
        if matches!(
            mouse.kind,
            MouseKind::ScrollUp
                | MouseKind::ScrollDown
                | MouseKind::ScrollLeft
                | MouseKind::ScrollRight
        ) && self
            .welcome
            .as_ref()
            .is_some_and(wire::Welcome::wheel_steps)
        {
            if let Some((previous, steps)) = &mut self.wheel
                && mouse == *previous
                && *steps < wire::MAX_WHEEL_STEPS
            {
                *steps += 1;
            } else {
                self.flush_wheel();
                self.wheel = Some((mouse, 1));
            }
        } else {
            self.send(ClientMsg::Input(mouse_out(mouse, 1)));
        }
    }

    pub fn send(&mut self, msg: ClientMsg) {
        crate::input_trace::note(|| {
            format!("window sends {}", crate::input_trace::client_msg(&msg))
        });
        self.flush_wheel();
        let Some(msg) = self.state_input(msg) else {
            return;
        };
        // Read from the person's system now: how long the dialog had stood on the screen.
        if matches!(msg, ClientMsg::Input(_))
            && let Some((dialog, ms)) = self.shown.seen(Instant::now())
        {
            let _ = self.conn.send(&ClientMsg::Seen { dialog, ms });
        }
        // A connection that's gone shows as closed at the next poll.
        let _ = self.conn.send(&msg);
    }

    /// The screen just written shows this workspace, uncovered: the dialog its last frame
    /// draws keeps the time it has stood, and one new to the screen stands once a look finds
    /// no input waiting (`Shown`).
    fn shown_now(&mut self) {
        self.shown.presented(self.frame_dialog);
        if let Some(state) = self.state.get_mut() {
            state.presented();
            state.settle_on_quiet();
            if let Some(msg) = state.window.watch_figures() {
                let _ = self.conn.send(&msg);
            }
            let out = state.rested(Instant::now());
            self.state_out(out);
        }
    }

    /// What the window drawn from data says of itself, where that's what is drawn: its
    /// server's facts are a frame's.
    fn of_state<T>(&self, ask: impl FnOnce(&state::Client) -> T) -> Option<T> {
        let state = self.state.borrow();
        state.as_ref().filter(|s| s.started()).map(ask)
    }

    /// Whether the window draws from the workspace's data.
    fn drawing_state(&self) -> bool {
        self.state
            .borrow()
            .as_ref()
            .is_some_and(state::Client::started)
    }

    /// Whether the keys pressed are a command's new ones, which Settings records.
    fn recording_keys(&self) -> bool {
        self.facts.recording_shortcut
            || (self.state.borrow().as_ref()).is_some_and(state::Client::recording_keys)
    }

    fn open_pending_compass(&mut self, waited: bool) {
        let Some(CompassOpen { root, preview }) = &self.pending_compass else {
            return;
        };
        if self.ended() {
            self.pending_compass = None;
            return;
        }
        if let Some(state) = self.state.get_mut().as_mut().filter(|s| s.started())
            && state.replica.minor >= cellix_wire::compass::SIDEBAR_SINCE
        {
            // A full first batch can leave the Compass reading for the next.
            if waited && state.window.over().is_some() {
                self.pending_compass = None;
                return;
            }
            if state.replica.compass.is_none() {
                return;
            }
            let out = state.window.open_project_compass(
                &mut state.replica,
                root,
                *preview,
                self.measure.as_ref(),
            );
            self.pending_compass = None;
            self.state_out(out);
            self.changed = true;
        } else if self.seq != 0 || self.drawing_state() {
            let path = root.display().to_string();
            self.pending_compass = None;
            self.command(WireCommand::OpenProjectCompass(path));
        }
    }

    /// Takes a message of the state route into the window, or hands it back.
    fn take_state(&mut self, msg: ServerMsg) -> Option<ServerMsg> {
        if !state::Client::wants(&msg) {
            return Some(msg);
        }
        let size = self.size();
        let kept = &mut self.kept;
        let named = self.file_named;
        let state = (self.state.get_mut()).get_or_insert_with(|| {
            state::Client::resuming(size, kept.take())
                .keeping_keys_in_file(named)
                .with_card_markdown(&crate::card_page::Pages)
                .with_documents(&crate::held_page::HeldPages)
        });
        let snapshot = matches!(msg, ServerMsg::Snapshot(_));
        let problems = state.problems.len();
        if snapshot {
            state.window.display_cell(
                self.measure
                    .cell_pixels()
                    .filter(|_| !self.measure.in_cells()),
                self.measure.row_air(),
            );
        }
        let out = state.take(msg);
        // Said before this window was there to be told.
        if snapshot && std::mem::take(&mut self.say_restarted) {
            state.window.said = Some(RESTARTED.into());
        }
        let unreadable = state.unreadable();
        // The workspace is back once a snapshot of it is applied, as a frame says it is.
        if snapshot
            && state.problems.len() == problems
            && matches!(self.notice, Some(Notice::Connecting | Notice::Starting))
        {
            self.notice = None;
        }
        self.state_out(out);
        if unreadable {
            // Twice something it can't read: the frames still say everything.
            self.frames_only = true;
            *self.state.get_mut() = None;
            #[cfg(unix)]
            self.reconnect(false);
        }
        self.changed = true;
        None
    }

    /// The person's input, to the window drawn from data: what it can do itself it does, and
    /// what changes the workspace goes as actions. Anything else goes on to the server.
    fn state_input(&mut self, msg: ClientMsg) -> Option<ClientMsg> {
        if !self.drawing_state() {
            return Some(msg);
        }
        let measure = self.measure.clone();
        let out = match msg {
            ClientMsg::Input(input) => {
                (self.state.get_mut().as_mut()).map(|state| state.input(&input, measure.as_ref()))
            }
            ClientMsg::Paste(paste) => (self.state.get_mut().as_mut()).map(|state| {
                // Copied on the person's computer, and this terminal client isn't there.
                let elsewhere = match &paste {
                    wire::Paste::Paths(paths) if !self.desktop => (paths.iter())
                        .any(|path| !Path::new(path).exists())
                        .then(|| crate::app::copied_elsewhere(paths)),
                    _ => None,
                };
                let out = match paste {
                    wire::Paste::Paths(paths) if elsewhere.is_some() => {
                        (state.window).paste_elsewhere(&mut state.replica, paths, measure.as_ref())
                    }
                    paste => (state.window).paste_data(&mut state.replica, paste, measure.as_ref()),
                };
                let elsewhere = elsewhere.filter(|_| !state.replica.explorer.transfers);
                if !out.is_empty() && state.window.said.is_none() {
                    state.window.said = elsewhere;
                }
                out
            }),
            other => return Some(other),
        }
        .unwrap_or_default();
        self.state_out(out);
        // The window says its pointer, where a frame window's server would send it.
        if let Some(state) = self.state.get_mut().as_ref() {
            self.pointer = state.pointer();
        }
        self.changed = true;
        None
    }

    fn state_out(&mut self, out: Vec<state::Out>) {
        for out in out {
            match out {
                state::Out::Send(msg) => {
                    let _ = self.conn.send(&msg);
                }
                state::Out::Clipboard(text) => self.clipboard = Some(text),
                state::Out::CommentPicture(number) => {
                    self.read_clipboard(PictureRead::Comment(number))
                }
            }
        }
    }

    /// The protocol minor its server's welcome said: 0 before it has.
    fn server_minor(&self) -> u16 {
        self.welcome.as_ref().map_or(0, |welcome| welcome.minor)
    }

    fn command(&mut self, command: WireCommand) {
        if matches!(
            command,
            WireCommand::OpenFile(_) | WireCommand::StartAgent(_) | WireCommand::LookAtAgent(_)
        ) {
            self.pending_compass = None;
        }
        self.send(ClientMsg::Command(command));
    }

    /// Whether the server has gone: it said goodbye, or the connection ended.
    pub fn ended(&self) -> bool {
        self.bye.is_some() || self.conn.closed()
    }

    fn size(&self) -> (u16, u16) {
        (self.display.cols, self.display.rows)
    }

    /// The frame taken in and not acknowledged yet, if any.
    #[cfg(test)]
    pub(crate) fn held_ack(&self) -> Option<u64> {
        self.unacked
    }

    /// A change to the workspace bar can take or give a row as a dialog opens.
    /// A click on the previous frame would land a row away on the server.
    pub(crate) fn frame_fits(&self) -> bool {
        // A window drawn from data draws at any size: no frame comes for it.
        self.notice.is_some()
            || self.drawing_state()
            || (self.seq != 0 && self.size() == (self.grid.width(), self.grid.height()))
    }

    fn handle(&mut self, event: Event) {
        self.flush_said();
        if self.notice.is_some() && !matches!(event, Event::Resize(..) | Event::Tick) {
            self.notice_input(&event);
            return;
        }
        match event {
            // Quit asked here is this window's: with other windows on the workspace it goes
            // alone, and only the last asks what Quit asks of the workspace.
            Event::Key(key) if quit_key(&self.keys, key, self.recording_keys()) => {
                self.run(Command::Quit);
            }
            // A numbered tab's key is one a server older than 1.28 cannot read: it gets nothing,
            // and the window sees no change, as a key it has no use for.
            Event::Key(key)
                if matches!(key.key, Key::Number(_))
                    && self
                        .welcome
                        .as_ref()
                        .is_none_or(|w| w.minor < wire::NUMBER_KEYS_SINCE) => {}
            Event::Key(key) => {
                self.last_press = Some(Instant::now());
                self.blink.restart();
                if self.facts.shortcut_actions
                    && !self.drawing_state()
                    && let Some(name) = self.keys.action(key)
                {
                    self.send(ClientMsg::Command(wire::WireCommand::Shortcut(name.into())));
                    return;
                }
                self.send(ClientMsg::Input(key_input(key)));
            }
            Event::Mouse(mouse) => {
                if matches!(
                    mouse.kind,
                    MouseKind::Left | MouseKind::Middle | MouseKind::Right
                ) {
                    self.last_press = Some(Instant::now());
                }
                if matches!(
                    mouse.kind,
                    MouseKind::Left | MouseKind::Middle | MouseKind::Right | MouseKind::Drag
                ) {
                    self.blink.restart();
                }
                self.mouse(mouse);
            }
            Event::Paste(text) => self.send(ClientMsg::Paste(wire::Paste::Text(text))),
            Event::Resize(width, height) => {
                if (self.display.cols, self.display.rows) != (width, height) {
                    self.notice_actions.set(NoticeActions::default());
                    self.display.cols = width;
                    self.display.rows = height;
                    let out = (self.state.get_mut().as_mut())
                        .map(|state| state.resize((width, height)))
                        .unwrap_or_default();
                    self.state_out(out);
                    let display = self.display.clone();
                    self.send(ClientMsg::Resize(display));
                    // Its buttons move, or might: their time starts again once shown.
                    self.nothing_shown();
                    // What it took at the old size won't be presented: after the resize, which
                    // leaves those frames nothing to answer, their credit goes back, so the
                    // server sends one at this size, in front or behind (Codex's final
                    // recheck, 5).
                    if let Some(seq) = self.unacked.take().max(self.presented.take()) {
                        self.send(ClientMsg::Ack { seq });
                    }
                    // fit() may have sent this just after the server took its turn.
                    if self.core.is_some() {
                        self.next = Some(Instant::now());
                    }
                }
            }
            // The in-process server shares the window's half-second tick.
            Event::Tick => self.tick = self.core.is_some(),
        }
        self.send_chrome();
    }

    fn run(&mut self, command: Command) {
        self.pending_compass = None;
        if self.notice.is_some() {
            // The workspace tile can still close this view while it waits.
            self.quit |= command == Command::Quit;
            return;
        }
        if matches!(command, Command::ShowMachine | Command::OpenWorkspace)
            && let Some(state) = self.state.get_mut().as_mut().filter(|s| s.started())
            && let Some(out) =
                state
                    .window
                    .command(&mut state.replica, command, self.measure.as_ref())
        {
            self.state_out(out);
            return;
        }
        let wire = match command {
            Command::Quit => {
                self.quitting = true;
                quit_request(self.closing)
            }
            Command::OpenWorkspace => WireCommand::OpenWorkspace,
            Command::SetupProjectHarness => WireCommand::SetupProjectHarness,
            Command::AdoptProjectHarness => WireCommand::AdoptProjectHarness,
            Command::ManageProjectHarness => WireCommand::ManageProjectHarness,
            command => {
                let Some((name, _)) = crate::palette::COMMANDS
                    .iter()
                    .find(|(_, cmd)| *cmd == command)
                else {
                    self.said
                        .borrow_mut()
                        .push("This command is unavailable in this workspace".into());
                    return;
                };
                WireCommand::Run((*name).to_owned())
            }
        };
        self.command(wire);
    }

    /// Copies the last frame into `grid`, which is the window's size: rows under the
    /// workspace's (the bar's) are the frame's colour, as `App::draw` fills them.
    fn draw(&self, grid: &mut Grid) {
        let previous_rows = match self.state.borrow_mut().as_mut() {
            Some(state) if state.started() => {
                // The person's own appearance and fonts, never the server's.
                state.window.theme = self.theme;
                // Its status row's words keep clear of the workspace chips, as a frame's do.
                state.window.chrome.room = self.chrome.room.get();
                // Its foot has what the frame route's has (#153).
                state.window.foot = self.foot();
                state.window.compass.wheel_lines = Some(self.display.wheel_lines);
                // The window draws at its own size, which leaves the workspace bar its row.
                let mut drawn = Grid::new(1, 1, self.theme.activity);
                state.draw(&mut drawn, &self.measure);
                let blinks = !state.replica.shell.steady_caret;
                let place = cellix_components::terminal::place_cursors(
                    &mut drawn,
                    blinks,
                    self.measure.in_cells(),
                );
                if self.blink.place.replace(place) != place {
                    self.blink.restart();
                }
                // Where its status row's paint is once the pictures not held yet are gone.
                let (from, to) = state.window.foot_paint();
                let kept = |end: usize| {
                    drawn
                        .paint
                        .iter()
                        .take(end)
                        .filter(|p| self.held.will_draw(p))
                        .count()
                };
                self.foot_paint.set((kept(from), kept(to)));
                // Its pictures' pixels, sent once as bitmaps, as a frame's are.
                self.held.fill(&mut drawn);
                fit(&drawn, grid, self.theme.activity);
                drawn.height()
            }
            _ => {
                self.draw_frame(grid);
                self.grid.height()
            }
        };
        grid.cursor_blinks &= self.blink.live && self.blink.focused;
        if let Some(notice) = &self.notice {
            grid.edge = Some(self.theme.activity.bg);
            grid.cursor = None;
            grid.caret = None;
            grid.cursor_blinks = false;
            // Keep the last view still, but replace its status. A second
            // crash could leave “Restarted” and a live spinner under Restart.
            grid.spinning = false;
            grid.turn = None;
            grid.row_bands = None;
            let y = self.display.rows.saturating_sub(1);
            // The live bar may have needed a separate workspace row. The notice fits
            // on one and the last frame still has Quit and the old message a row up.
            if previous_rows > 0 && previous_rows <= y {
                let old = Rect::new(0, previous_rows - 1, grid.width(), 1);
                grid.clear_paint_in(old);
                grid.fill(old, self.theme.activity);
            }
            let area = Rect::new(0, y, grid.width(), 1);
            grid.clear_paint_in(area);
            grid.fill(area, self.theme.status);
            let (left, right) = self.chrome.room.get();
            let quit = self.notice_quit();
            let words_end = quit.map_or(grid.width().saturating_sub(right), |quit| {
                cellix_components::foot::last(grid.width(), Some(quit.cell)).saturating_sub(right)
            });
            let status = match notice {
                Notice::Version { .. } => "Restart required",
                Notice::Stopped(_) => "Server stopped",
                Notice::Connecting => "Reconnecting…",
                Notice::Starting => "Starting…",
            };
            // Said in what it is: a server to restart waits on the person, in the amber; one
            // that stopped has failed, in the red (#154).
            let colour = match notice {
                Notice::Version { .. } => Some(Want::Approval),
                Notice::Stopped(_) => Some(Want::Failed),
                Notice::Connecting | Notice::Starting => None,
            };
            // The shared row already leaves half the gap on either side of the rule.
            let start = left.max(1);
            let end = f32::from(start) + self.measure.width(status, cellix_render::Font::default());
            let mut actions = NoticeActions::default();
            if colour.is_some() && end <= f32::from(words_end) {
                actions.status = Some((y, f32::from(start), end));
            }
            grid.label(
                start,
                y,
                status,
                Style {
                    fg: colour.map_or(self.theme.status.fg, |want| want.colour(&self.theme)),
                    ..self.theme.status
                },
                words_end,
            );
            // What works with no server stands at the bar's end, where it stands on the live
            // bar: Quit, as the Quit key does here; Restart is the notice's own (#158).
            if let Some(quit) = quit {
                let one_row = !self.chrome.own_row.get();
                let look = (&self.theme, self.measure.as_ref(), one_row);
                let hovered = self.notice_quit_hover;
                crate::app::draw_quit(grid, quit.cell, hovered, look, quit.placed);
            }
            self.draw_notice(grid, notice, &mut actions);
            self.notice_actions.set(actions);
        }
    }

    /// Quit at the bar's end while a notice stands, placed as the live bar places it: none
    /// in Desktop, which has its own way to quit, nor where the window is too narrow (#158).
    fn notice_quit(&self) -> Option<NoticeQuit> {
        use cellix_components::foot;
        if self.notice.is_none() || self.desktop {
            return None;
        }
        let (width, height) = self.size();
        let cell = foot::quit_cell((width, height))?;
        let measure = self.measure.as_ref();
        let ends = foot::Ends {
            sign: None,
            width,
            last: foot::last(width, Some(cell)),
            quit: true,
            framed: false,
            bell: (None, false),
            compass: None,
        };
        let end = foot::place(measure, &ends);
        let placed = end.and_then(|end| Some((end.quit?, end.line?)));
        // The bar's one gap before its line, as before any of its items.
        let gap = crate::measures::columns(crate::measures::STATUS_ITEM_GAP, measure);
        let words_end = placed.zip(gap).map(|((_, line), gap)| line - gap);
        Some(NoticeQuit {
            cell,
            placed,
            words_end,
        })
    }

    /// Whether a place is on Quit at the bar's end while a notice stands: its chip where it's
    /// placed by pixels, else its cell.
    fn on_notice_quit(&self, mouse: &MouseEvent) -> bool {
        self.notice_quit().is_some_and(|quit| match quit.placed {
            Some(((from, to), _)) => mouse.y == quit.cell.y && (from..to).contains(&mouse.fine_x),
            None => quit.cell.contains(mouse.x, mouse.y),
        })
    }

    /// The bar's items the server drew, while they're drawn: a notice says what it says in
    /// their place, so they take no room (321-server-stopped), but for Quit, which works with
    /// no server (#158).
    fn status_items(&self) -> Option<wire::StatusItems> {
        if self.notice.is_some() {
            let quit = self.notice_quit()?;
            let (width, _) = self.size();
            return Some(wire::StatusItems {
                tail: Some(cellix_components::foot::last(width, Some(quit.cell))),
                ..Default::default()
            });
        }
        let state = self.state.borrow();
        match state.as_ref().filter(|state| state.started()) {
            // A state window places its own, as the frame route's App does (#153).
            Some(state) => {
                let spots = state.window.foot_spots();
                // Only a frame sends ViewFacts. A state window measures its own bar,
                // including the Compass chip when there are tracked folders.
                let measure = self.measure.as_ref();
                let compass = state
                    .window
                    .compass_words(&state.replica)
                    .map(|(name, needs)| {
                        cellix_components::foot::compass_cells((name, needs.as_deref()), &|words| {
                            App::measured_status_span(measure, words)
                        })
                    });
                let quit = !self.desktop
                    && cellix_components::foot::quit_cell(state.window.size).is_some();
                Some(wire::StatusItems {
                    workspaces: spots.workspaces,
                    compass: spots.compass,
                    bell: spots.bell,
                    tail: spots.tail(),
                    full: App::status_room_for(
                        measure,
                        quit,
                        !self.desktop,
                        compass,
                        spots.update.map_or(0, |(at, end)| end - at + 1),
                    ),
                })
            }
            None => Some(self.facts.status_items.clone()),
        }
    }

    /// Where a state window's words before the items at the bar's end stop, where they're
    /// placed by pixels.
    fn status_words_end(&self) -> Option<f32> {
        if self.notice.is_some() {
            return self.notice_quit()?.words_end;
        }
        let state = self.state.borrow();
        let state = state.as_ref().filter(|state| state.started())?;
        state.window.foot_spots().words_end()
    }

    /// What a state window's foot shows that the client knows: what waits, which the bell
    /// counts, and whether it has Quit and the items of a framed window.
    fn foot(&self) -> state::window::Foot {
        let rows = self.listed();
        let count = crate::inbox::count(&rows);
        let showing = self.chrome.above.get();
        state::window::Foot {
            waiting: self
                .inbox
                .iter()
                .filter(|item| item.kind.needs_you())
                .count(),
            bell: cellix_components::foot::Bell {
                digits: (count > 0).then(|| count.to_string()),
                lit: crate::inbox::bell_colour(&rows, &self.theme),
                showing: showing == Some(Tab::Notifications),
            },
            first: (rows.first()).map(|row| (row.item.title.clone(), row.place.clone(), row.here)),
            quit: !self.desktop,
            framed: !self.desktop,
            desktop: self.desktop,
            above: showing.map(tab_out),
            bar_row: self.chrome.own_row.get(),
        }
    }

    /// What waits, as the bar's layer lists it: every workspace's where the bar shares it,
    /// else this one's own.
    fn listed(&self) -> Vec<Listed> {
        if let Some(shared) = &self.chrome.inbox_shared {
            return shared.clone();
        }
        let place = self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let rows = (self.inbox.iter()).map(|item| Listed {
            root: self.root.clone(),
            place: place.clone(),
            here: true,
            answerable: self.answerable.contains(&item.key),
            asked: (self.asked.iter())
                .find(|(key, _)| *key == item.key)
                .map(|(_, asked)| asked.clone())
                .unwrap_or_default(),
            item: item.clone(),
        });
        crate::inbox::sorted(rows.collect())
    }

    /// A press on a state window's foot that's the client's to act on: Workspaces and the
    /// bell open the bar's layer, as a frame window's server asks it to, and Quit quits.
    /// What else is there the window does itself.
    fn foot_press(&mut self, mouse: &MouseEvent) -> bool {
        use state::window::FootItem;
        if mouse.kind != MouseKind::Left || !self.drawing_state() || self.notice.is_some() {
            return false;
        }
        let item = (self.state.get_mut().as_ref())
            .and_then(|state| state.window.foot_at(mouse.x, mouse.y));
        if let Some(tab) = foot_layer(item) {
            self.requests.push_back(WorkspaceRequest::Above(tab));
        } else if matches!(item, Some(FootItem::Quit)) {
            self.run(Command::Quit);
        } else {
            return false;
        }
        self.changed = true;
        true
    }

    fn draw_frame(&self, grid: &mut Grid) {
        fit(&self.grid, grid, self.theme.activity);
    }

    /// The notice over the workspace, drawn as the workspace's own dialogs are: its title,
    /// what it means, how to recover and, after a stop, its recent log.
    fn draw_notice(&self, grid: &mut Grid, notice: &Notice, actions: &mut NoticeActions) {
        use crate::measures::{DialogLast, button_cells, dialog_lifts, roomy};
        let measure = self.measure.as_ref();
        let theme = &cellix_components::palette::overlay_theme(&self.theme, measure);
        let (width, height) = self.size();
        let wide = NOTICE_WIDTH.min(width);
        let font = cellix_render::Font::default();
        let mut lines = crate::app::wrap_words(
            &notice.detail(),
            f32::from(wide.saturating_sub(4)),
            &|line: &str| measure.width(line, font),
        );
        if let Some(log) = self
            .notice_log
            .as_ref()
            .filter(|_| matches!(notice, Notice::Stopped(_)))
        {
            let room = height.saturating_sub(7 + lines.len() as u16) as usize;
            if room > 0 {
                lines.push("Recent entries in server.log".into());
                for line in log.iter().skip(log.len().saturating_sub(room)) {
                    lines.push(crate::measures::elide(
                        line,
                        f32::from(wide.saturating_sub(4)),
                        measure,
                    ));
                }
            }
        }
        let row = 2 + lines.len() as u16 + u16::from(!roomy(measure));
        let foot = if roomy(measure) && !measure.in_cells() {
            1
        } else {
            2
        };
        let tall = row + foot;
        let area = Rect::new(
            (width - wide) / 2,
            (height / 3).min(height.saturating_sub(tall)),
            wide,
            tall,
        );
        cellix_components::palette::clear_shadow(grid, area);
        crate::palette::popup(grid, area, theme);
        let (lift, raise) = dialog_lifts(DialogLast::Words, measure);
        let words = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..base
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let right = area.right().saturating_sub(1);
        let title = if self.restarted && *notice == Notice::Connecting {
            "The workspace's server stopped".into()
        } else {
            notice.title()
        };
        grid.label(area.x + 2, area.y + 1, &title, strong, right);
        for (i, line) in lines.iter().enumerate() {
            grid.label(area.x + 2, area.y + 2 + i as u16, line, dim, right);
        }
        grid.lift_since(words, lift);
        let buttons = grid.painted_so_far();
        let label = notice.button();
        if label.is_empty() || area.y + row >= height.saturating_sub(1) {
            return;
        }
        let cells = button_cells(label, measure);
        let across = cells.chars().count() as u16;
        if across + 4 > wide {
            return;
        }
        let at = (area.right() - 2 - across, area.y + row);
        let style = Style {
            fg: theme.button_text,
            bg: theme.button,
            ..base
        };
        grid.large_button(at.0, at.1, &cells, label, theme.button, style);
        actions.restart = Some(NoticeButton { at, across, raise });
        if cfg!(unix)
            && matches!(notice, Notice::Stopped(_))
            && (height >= 8 + lines.len() as u16 || self.notice_log.is_some())
        {
            let label = if self.notice_log.is_some() {
                "Hide Log"
            } else {
                "Show Log"
            };
            let cells = button_cells(label, measure);
            let across = cells.chars().count() as u16;
            if area.x + 2 + across < at.0 {
                let at = (at.0 - 1 - across, at.1);
                let bg = theme.secondary(theme.popup, false);
                grid.large_button(at.0, at.1, &cells, label, bg, Style { bg, ..base });
                actions.log = Some(NoticeButton { at, across, raise });
            }
        }
        grid.lift_since(buttons, raise);
    }

    /// Input while the notice stands: its button, or Enter, does what it says; nothing
    /// else reaches a workspace that isn't there.
    fn notice_input(&mut self, event: &Event) {
        if matches!(event, Event::Key(key) if self.keys.command(*key) == Some(Command::Quit)) {
            self.quit = true;
            return;
        }
        if let Event::Mouse(mouse) = event {
            let on_quit = self.on_notice_quit(mouse);
            if mouse.kind == MouseKind::Left && on_quit {
                self.quit = true;
                return;
            }
            if on_quit != self.notice_quit_hover {
                self.notice_quit_hover = on_quit;
                self.changed = true;
            }
        }
        if matches!(self.notice, Some(Notice::Connecting | Notice::Starting)) {
            return;
        }
        let actions = self.notice_actions.get();
        let pressed = match event {
            Event::Key(key) if key.key == Key::Esc && self.notice_log.is_some() => {
                self.notice_log = None;
                self.notice_actions.set(NoticeActions::default());
                self.changed = true;
                return;
            }
            Event::Key(key) => key.key == Key::Enter,
            Event::Mouse(mouse) if mouse.kind == MouseKind::Left => {
                if matches!(self.notice, Some(Notice::Stopped(_)))
                    && actions.log.is_some_and(|button| button.hit(mouse))
                {
                    if self.notice_log.take().is_none() {
                        self.notice_log = Some(crate::hold::server_log_tail(&self.root));
                    }
                    self.notice_actions.set(NoticeActions::default());
                    self.changed = true;
                    return;
                }
                actions.restart.is_some_and(|button| button.hit(mouse))
                    || actions.status.is_some_and(|(y, start, end)| {
                        mouse.y == y && (start..end).contains(&mouse.fine_x)
                    })
            }
            _ => false,
        };
        if pressed {
            self.restart();
        }
    }

    /// Only a press on a version notice can replace a live server.
    fn restart(&mut self) {
        self.restarted = false;
        self.reconnect(matches!(self.notice, Some(Notice::Version { .. })));
    }

    #[cfg(unix)]
    fn reconnect(&mut self, replace: bool) {
        self.link_lost();
        // A new connection is covered until it's told otherwise.
        self.covered_said = None;
        let root = self.root.clone();
        let runtime = self.runtime.clone();
        let state = if self.frames_only { 0 } else { state_offered() };
        let greeting = hello(
            self.display.clone(),
            runtime.as_deref(),
            &self.settings,
            state,
        );
        let (send, receive) = std::sync::mpsc::channel();
        self.connecting = Some(receive);
        self.starting = Default::default();
        let starting = self.starting.clone();
        self.notice = Some(Notice::Connecting);
        self.notice_actions.set(NoticeActions::default());
        self.notice_log = None;
        self.changed = true;
        std::thread::spawn(move || {
            let reach = || {
                if replace {
                    crate::server::step_down(&root);
                }
                let mut bytes = Vec::new();
                wire::write(&mut bytes, &greeting, false)?;
                let said = || {
                    starting.store(true, std::sync::atomic::Ordering::SeqCst);
                    crate::wake::poke();
                };
                crate::server::reach_saying(&root, &bytes, runtime.as_deref(), said)
            };
            let _ = send.send(reach());
            crate::wake::poke();
        });
    }

    #[cfg(not(unix))]
    fn reconnect(&mut self, _: bool) {}

    #[cfg(unix)]
    fn take_connection(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(receive) = &self.connecting else {
            return;
        };
        let answer = match receive.try_recv() {
            Err(TryRecvError::Empty) => {
                if matches!(self.notice, Some(Notice::Connecting))
                    && self.starting.load(std::sync::atomic::Ordering::SeqCst)
                {
                    self.notice = Some(Notice::Starting);
                    self.changed = true;
                }
                return;
            }
            Err(TryRecvError::Disconnected) => Err(io::Error::other("connection interrupted")),
            Ok(result) => result,
        };
        self.connecting = None;
        let fresh = answer.and_then(|answer| {
            Self::from_answer(
                &self.root,
                &self.display,
                self.runtime.as_deref(),
                answer,
                self.settings.clone(),
            )
        });
        match fresh {
            Ok(mut fresh) => {
                // Keep the last screen until a whole frame replaces it. No pending
                // input, clipboard or transfer belongs to the new connection.
                std::mem::swap(&mut fresh.grid, &mut self.grid);
                fresh.chrome = std::mem::take(&mut self.chrome);
                fresh.chrome.sent = None;
                fresh.blink.focused = self.blink.focused;
                fresh.terminal_clipboard = self.terminal_clipboard;
                fresh.restarted = self.restarted;
                fresh.pending_files = std::mem::take(&mut self.pending_files);
                // Only where the state window stood goes on, for the new server's start of the
                // route to find: a server that doesn't start it draws frames, and none of the
                // old replica is drawn or sent. One that fell back to frames stays on them.
                // Only between servers that both send a pathless tab's path empty (1.22): one
                // before sends its title there, which a kept place would take for a file.
                let paths = |w: &Option<wire::Welcome>| w.as_ref().is_some_and(|w| w.minor >= 22);
                fresh.kept = (paths(&self.welcome) && paths(&fresh.welcome))
                    .then(|| {
                        (self.state.get_mut().as_ref())
                            .and_then(state::Client::kept)
                            .or_else(|| self.kept.take())
                    })
                    .flatten();
                fresh.frames_only = self.frames_only;
                // Another link, counted as the last was lost (`link_lost`): nothing shown
                // over the last answers over this one.
                fresh.link = self.link;
                fresh.next_press = self.next_press;
                fresh.answer_notes = std::mem::take(&mut self.answer_notes);
                *self = fresh;
                if self.welcome.is_some() {
                    self.notice = Some(Notice::Connecting);
                    self.send(ClientMsg::Resize(self.display.clone()));
                    self.send_chrome();
                    self.send(ClientMsg::Focus(self.blink.focused));
                    if !self.pending_files.is_empty() {
                        for path in std::mem::take(&mut self.pending_files) {
                            self.command(WireCommand::OpenFile(path));
                        }
                        self.command(WireCommand::KeepKeysInFile);
                    }
                    if self.restarted {
                        self.say_restarted = true;
                        self.command(WireCommand::Say(RESTARTED.into()));
                    }
                }
            }
            Err(e) => {
                self.notice = Some(Notice::Stopped(e.to_string()));
            }
        }
        self.changed = true;
    }

    /// What the server's answer says of its version: another major stops here with a notice;
    /// the same major with another version is said once, quietly.
    fn check_version(&mut self) {
        if let Some(refused) = &self.refused {
            let older = match refused.reason {
                wire::RefuseReason::TooOld => false,
                wire::RefuseReason::TooNew => true,
                _ => {
                    self.notice = Some(Notice::Stopped(format!(
                        "Connection refused ({:?})",
                        refused.reason
                    )));
                    return;
                }
            };
            self.notice = Some(Notice::Version {
                version: refused.version.clone(),
                older,
            });
            return;
        }
        let mine = env!("CARGO_PKG_VERSION");
        if let Some(welcome) = &self.welcome
            && welcome.version != mine
            && !self.told_version
        {
            self.told_version = true;
            let words = format!(
                "This workspace runs Cellix {}, this window {mine}",
                welcome.version
            );
            self.said.borrow_mut().push(words);
        }
    }

    /// A server over the socket that went without saying it ended for good: one stepping
    /// down for a newer Cellix or taken over is reached again; one that stopped by itself is
    /// started again once, and asked about the next time.
    fn follow_server(&mut self) {
        if self.core.is_some()
            || self.quit
            || matches!(
                self.notice,
                Some(Notice::Version { .. } | Notice::Stopped(_))
            )
        {
            return;
        }
        let handed_on = matches!(
            self.bye,
            Some(wire::ByeReason::Upgrading | wire::ByeReason::Replaced)
        );
        let crashed = self.bye.is_none() && self.conn.closed();
        if handed_on {
            self.reconnect(false);
        } else if crashed && !self.restarted {
            self.restarted = true;
            self.reconnect(false);
        } else if crashed {
            self.link_lost();
            self.notice = Some(Notice::Stopped("It stopped again".to_string()));
            self.changed = true;
        }
    }

    /// The link to the server is gone, whatever comes next: nothing shown over it answers over
    /// another, and a row's answer sent on it that hasn't been heard of may or may not have
    /// arrived. Said here, at once, never sent again, and never waiting for a link to come
    /// back (codex-106 on 6aaa16f3, 7).
    fn link_lost(&mut self) {
        self.pending_compass = None;
        self.link += 1;
        (self.unacked, self.presented) = (None, None);
        // Every offer goes with it: a row answers again only once a summary on a new link
        // offers it (claude-1).
        self.asked.clear();
        self.answerable.clear();
        if !std::mem::take(&mut self.pressed).is_empty() {
            self.answer_notes.push(crate::above::ANSWER_UNCONFIRMED);
            self.changed = true;
        }
    }

    /// Takes everything that has come. Says whether anything changed.
    fn poll(&mut self) -> bool {
        self.flush_wheel();
        // All Projects and the shared inbox belong to this window. The
        // server's reader only wakes its own App. Collect the local reader's
        // answers even when the server has sent no new frame.
        if self.chrome.front {
            self.changed |= self.compass.poll();
        }
        #[cfg(unix)]
        if self.connecting.is_some() {
            self.take_connection();
            if self.connecting.is_some() || matches!(self.notice, Some(Notice::Stopped(_))) {
                return std::mem::take(&mut self.changed);
            }
        }
        self.flush_said();
        if self.reading.is_some_and(|(_, at)| at.elapsed() > READ_WAIT) {
            self.answer_clipboard(None);
        }
        self.send_chrome();
        if let Some(core) = &self.core {
            self.next = core
                .borrow_mut()
                .step_in_window(Instant::now(), std::mem::take(&mut self.tick));
        }
        while let Some(msg) = self.conn.try_recv() {
            self.take(msg);
        }
        self.open_pending_compass(true);
        if self.refused.is_some() && self.notice.is_none() {
            self.check_version();
            self.changed = true;
        }
        self.follow_server();
        std::mem::take(&mut self.changed)
    }

    /// The server lets go of this view's drags at any `Resize` from a terminal's window: its
    /// display again, though it's the same, is the word for it.
    fn let_go_of_drags(&mut self) {
        // A state window's drags are its own, and no resize sent tells it.
        if let Some(state) = self.state.get_mut() {
            state.window.let_go_of_drags();
        }
        if std::mem::take(&mut self.holds_button) {
            self.resend_display();
        }
    }

    pub(crate) fn set_display(&mut self, display: wire::Display) {
        if display == self.display {
            return;
        }
        let out = (self.state.get_mut().as_mut())
            .map(|state| {
                state.resize_display(
                    (display.cols, display.rows),
                    display.cell.map(|(w, h)| (w.into(), h.into())),
                    display.rows_tall,
                )
            })
            .unwrap_or_default();
        self.state_out(out);
        self.display = display;
        self.resend_display();
    }

    /// Nothing on the screen stands where it was seen, in either kind of window.
    fn nothing_shown(&mut self) {
        self.shown.unseen();
        if let Some(state) = self.state.get_mut() {
            state.unseen();
        }
    }

    fn resend_display(&mut self) {
        self.send(ClientMsg::Resize(self.display.clone()));
        // Its buttons move, or might: their time starts again once shown.
        self.nothing_shown();
        // What it took in at the old size won't be presented now: acknowledged, after the
        // resize, so the server forgets what those frames showed and sends one at the new
        // size rather than wait for them.
        if let Some(seq) = self.unacked.take().max(self.presented.take()) {
            self.send(ClientMsg::Ack { seq });
        }
        if self.core.is_some() {
            self.next = Some(Instant::now());
        }
    }

    fn take(&mut self, msg: ServerMsg) {
        crate::input_trace::note(|| {
            format!("window receives {}", crate::input_trace::server_msg(&msg))
        });
        let Some(msg) = self.take_state(msg) else {
            return;
        };
        match msg {
            ServerMsg::Welcome(welcome) => {
                self.welcome = Some(welcome);
                self.check_version();
            }
            ServerMsg::Refused(refused) => self.refused = Some(refused),
            ServerMsg::View(facts) => self.take_facts(facts),
            ServerMsg::Frame(frame) => {
                if frame.base != 0 && frame.base != self.seq {
                    self.send(ClientMsg::Redraw);
                    return;
                }
                let seq = frame.seq;
                let dialog = frame.dialog;
                if let Some(hint) = &frame.scroll {
                    let area = hint.area;
                    self.scroll = Some((area, hint.rows));
                }
                let caret = (self.grid.cursor, self.grid.caret);
                match wire::grid::apply(&mut self.grid, frame, &self.held) {
                    Ok(()) => {
                        self.seq = seq;
                        self.frame_dialog = dialog;
                        if matches!(self.notice, Some(Notice::Connecting | Notice::Starting)) {
                            self.notice = None;
                        }
                        if (self.grid.cursor, self.grid.caret) != caret {
                            self.blink.restart();
                        }
                        crate::input_trace::note(|| {
                            format!(
                                "window took frame {seq} at {}x{}, fits {}",
                                self.grid.width(),
                                self.grid.height(),
                                self.frame_fits()
                            )
                        });
                        if self.frame_fits() {
                            self.unacked = Some(seq);
                        } else {
                            // At a size the window no longer has, it's never presented:
                            // acknowledged now, or the server would wait for it for good.
                            self.send(ClientMsg::Ack { seq });
                        }
                    }
                    Err(_) => {
                        self.scroll = None;
                        self.send(ClientMsg::Redraw);
                    }
                }
                self.changed = true;
            }
            ServerMsg::Bitmap(head) => {
                let _ = self.held.take(head);
            }
            ServerMsg::ForgetBitmaps(ids) => self.held.forget(&ids),
            // The terminal flushes these after presenting. A copy, a pointer
            // change or a transfer may arrive with no change to the grid.
            ServerMsg::Pointer(pointer) => {
                self.changed |= self.pointer != pointer;
                self.pointer = pointer;
            }
            ServerMsg::Clipboard(text) => {
                self.clipboard = Some(text);
                self.changed = true;
            }
            ServerMsg::ReadClipboard { id } => self.read_clipboard(PictureRead::Server(id)),
            ServerMsg::Notify { body, kind, .. } => {
                self.fresh.push((body, kind == wire::NotifyKind::NeedsYou));
            }
            ServerMsg::Summary(summary) => self.take_summary(summary),
            ServerMsg::Transfer(packet) => {
                self.changed = true;
                self.terminal.push(packet);
            }
            // What came of a row's answer this window sent on this link (#172): said where it
            // didn't answer; one not sent from here is another window's, and isn't.
            ServerMsg::ListAnswered { press, outcome } => {
                let before = self.pressed.len();
                self.pressed.retain(|p| *p != press);
                if self.pressed.len() < before
                    && let Some(words) = crate::above::outcome_words(outcome)
                {
                    self.answer_notes.push(words);
                    self.changed = true;
                }
            }
            ServerMsg::Workspace(ask) => {
                if let Some(request) = request_in(ask) {
                    self.requests.push_back(request);
                    self.changed = true;
                }
            }
            ServerMsg::Display(change) => {
                if let Some(on) = change.notify {
                    self.save_window_setting("notify", on.into());
                    self.settings.notify = Some(on);
                }
                if let Some(keys) = change.keyboard {
                    self.save_keyboard(keys);
                }
                if change.import_vscode == Some(true) {
                    let data = crate::settings::home()
                        .and_then(|h| crate::vscode_import::find(&h))
                        .map(|p| crate::vscode_import::read_folder(&p))
                        .and_then(|import| {
                            if let Some(value) = import.settings.get("cursor_blink") {
                                self.save_window_setting("cursor_blink", value.clone());
                            }
                            serde_json::to_string(&import).ok()
                        });
                    self.send(ClientMsg::Command(wire::WireCommand::Imported(data)));
                }
                if change.open_settings == Some(true) {
                    self.change.open_settings = Some(true);
                }
                if change.font.is_some() {
                    self.change.font = change.font;
                }
                if change.smooth.is_some() {
                    self.change.smooth = change.smooth;
                }
                if change.rows_tall.is_some() {
                    self.change.rows_tall = change.rows_tall;
                }
                // The greeting reports the existing settings. Reapplying the
                // same zoom would cover restore messages with a cell-tier hint.
                if let Some(size) = change.interface_size
                    && (self.seq != 0 || size != self.display.interface_size)
                {
                    self.change.interface_size = Some(size);
                }
            }
            ServerMsg::Bye { reason } => {
                self.bye = Some(reason);
                // Quit's Stop, or asked to end: the workspace is gone from this window. One
                // stepping down for a newer Cellix, or taken over, is reached again.
                let ends = matches!(reason, wire::ByeReason::Stopped | wire::ByeReason::Shutdown);
                self.quit |= ends;
                // Gone from this window before the next poll: what was pressed in it, unheard
                // of, is said now (codex-106 on e5e830bc, 2).
                if ends {
                    self.link_lost();
                }
                self.changed = true;
            }
            ServerMsg::Browser { .. }
            | ServerMsg::BrowserAction(_)
            | ServerMsg::Title(_)
            | ServerMsg::Said(_)
            | ServerMsg::Profile(_)
            // The terminal client doesn't offer state yet (#115 step 4).
            | ServerMsg::StateStart(_)
            | ServerMsg::Snapshot(_)
            | ServerMsg::Delta(_)
            | ServerMsg::Reply(_)
            | ServerMsg::StoredPaste { .. }
            | ServerMsg::NotStopped { .. }
            // A terminal client forwards no ports of its own, and copies no files.
            | ServerMsg::StopForward(_)
            | ServerMsg::Files(_)
            // A window's Shutdown asks to end what can't move, so only `cellix server
            // restart` is ever told the server stays.
            | ServerMsg::Staying { .. }
            // Only `cellix server stop` asks to stop whatever runs, so only it is told.
            | ServerMsg::Ended { .. }
            | ServerMsg::Unknown => {}
        }
    }

    fn save_window_setting(&mut self, name: &str, value: serde_json::Value) {
        #[cfg(test)]
        if crate::settings::TEST_HOME.with(|h| h.borrow().is_none()) {
            return;
        }
        if let Some(path) = crate::settings::Settings::user_file()
            && let Err(error) =
                crate::settings::Settings::store_scoped(&path, &self.root, name, value)
        {
            self.send(ClientMsg::Command(wire::WireCommand::Say(format!(
                "Couldn't save: {error}"
            ))));
        }
    }

    fn save_keyboard(&mut self, keys: wire::Keyboard) {
        if self.settings.keybindings != keys.keybindings {
            self.keys = crate::keys::Bindings::new(&keys.keybindings);
            self.save_window_setting("keybindings", serde_json::json!(keys.keybindings));
            self.settings.keybindings = keys.keybindings;
        }
        if self.settings.keymap != keys.keymap {
            self.save_window_setting("keymap", keys.keymap.clone().into());
            self.settings.keymap = keys.keymap;
        }
        if self.settings.vscode_imported != keys.vscode_imported {
            self.save_window_setting("vscode_imported", keys.vscode_imported.into());
            self.settings.vscode_imported = keys.vscode_imported;
        }
    }

    fn take_summary(&mut self, mut summary: wire::Summary) {
        summary.carry_announcements(&self.summary);
        let now = Instant::now();
        self.inbox = (summary.inbox.iter())
            .filter_map(|item| waiting_in(item, now))
            .collect();
        // An older server may still offer to answer from its list: not here, in 0.39.2.
        self.answerable = (summary.inbox.iter())
            .filter(|item| item.answerable && crate::above::LISTS_ANSWER)
            .map(|item| item.key.clone())
            .collect();
        // Only from a server that said it answers from a list, and for a numbered row
        // (codex-106 on 6aaa16f3, 8).
        let answers = self.server_minor() >= wire::LIST_ANSWERS_SINCE;
        self.asked = (summary.inbox.iter())
            .filter(|item| answers && item.occurrence != 0)
            .filter(|item| item.allow_once || item.reject_once)
            .map(|item| {
                let asked = crate::inbox::Asked {
                    words: item.words.clone(),
                    allow_once: item.allow_once,
                    reject_once: item.reject_once,
                };
                (item.key.clone(), asked)
            })
            .collect();
        // The server can also receive Quit through a command inside its own palette.
        match summary.quit.result {
            wire::QuitResult::Kept | wire::QuitResult::Stopped => self.quit = true,
            wire::QuitResult::Cancelled => self.quitting = false,
            _ => {}
        }
        self.summary = summary;
        self.changed = true;
    }

    fn take_facts(&mut self, facts: wire::ViewFacts) {
        // The hit targets, pending work and status paint range describe the
        // incoming frame. Presenting the old grid with them races that frame.
        // Transfers still need a flush, as does the window's own rail.
        self.changed |= self.facts.transfer != facts.transfer
            || self.facts.agents_layout != facts.agents_layout
            || self.facts.agents_rail != facts.agents_rail
            || self.facts.layout_session != facts.layout_session;
        self.facts = facts;
    }

    /// Says what the window shows around the workspace, when that changed.
    fn send_chrome(&mut self) {
        // Each side ages the same inbox items. Time alone must not trigger
        // another Chrome, another draw, and another wake on an idle connection.
        if let Some((at, previous)) = &self.chrome.sent
            && *previous == self.chrome_at(*at)
        {
            return;
        }
        let now = Instant::now();
        let chrome = self.chrome_at(now);
        self.chrome.sent = Some((now, chrome.clone()));
        self.send(ClientMsg::Chrome(chrome));
    }

    fn chrome_at(&self, at: Instant) -> wire::Chrome {
        // Each kind as this server reads it; until its Welcome says how new it is, as every
        // server does, and again once that's known (`send_chrome` sends what changed).
        let minor = self.welcome.as_ref().map_or(0, |welcome| welcome.minor);
        let room = self.chrome.room.get();
        let bar = if room == (0, 0) && self.chrome.own_row.get() {
            wire::BarPlace::OwnRow
        } else if room == (0, 0) {
            wire::BarPlace::None
        } else {
            wire::BarPlace::SharedRow {
                left: room.0,
                right: room.1,
            }
        };
        wire::Chrome {
            bar,
            above: self.chrome.above.get().map(tab_out),
            workspaces: u16::try_from(self.chrome.workspaces).unwrap_or(u16::MAX),
            inbox_shared: (self.chrome.inbox_shared.iter().flatten())
                .map(|row| listed_out(row, at, minor))
                .collect(),
            agents_column: None,
            front: self.chrome.front,
        }
    }

    fn flush_said(&mut self) {
        let said = std::mem::take(&mut *self.said.borrow_mut());
        for text in said {
            self.command(WireCommand::Say(text));
        }
    }

    fn tick_mark(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut mark = std::collections::hash_map::DefaultHasher::new();
        self.seq.hash(&mut mark);
        format!("{:?}", self.summary).hash(&mut mark);
        mark.finish()
    }

    fn take_printed(&mut self) -> (bool, bool) {
        (false, false)
    }

    fn soon(&self) -> bool {
        self.reading.is_some()
    }

    fn set_focused(&mut self, focused: bool) {
        self.blink.focused = focused;
        if focused {
            self.blink.restart();
        } else {
            self.last_press = None;
            self.answer_clipboard(None);
        }
        self.send(ClientMsg::Focus(focused));
    }

    fn next_blink(&self, grid: &Grid) -> Option<Instant> {
        let blinks = self.blink.focused && self.blink.live;
        if !grid.blinks() || self.measure.in_cells() || !blinks {
            return None;
        }
        let since = self.blink.since.get();
        let halves =
            Instant::now().saturating_duration_since(since).as_millis() / BLINK.as_millis();
        let next = u32::try_from(halves + 1).unwrap_or(u32::MAX);
        Some(since + BLINK * next)
    }

    fn tile_state(&self) -> TileState {
        let ago = |ms: u64| {
            Instant::now()
                .checked_sub(Duration::from_millis(ms))
                .unwrap_or_else(Instant::now)
        };
        match self.summary.tile {
            wire::TileState::NeedsYou => TileState::NeedsYou,
            wire::TileState::Working => TileState::Working,
            wire::TileState::Done { ago_ms } => TileState::Done(ago(ago_ms)),
            wire::TileState::Stopped(n) => TileState::Stopped(n as usize),
            wire::TileState::Idle => TileState::Idle,
            wire::TileState::Nothing | wire::TileState::Unknown => TileState::Nothing,
        }
    }

    fn agent_rows(&self) -> Vec<Row> {
        let now = Instant::now();
        (self.summary.agents.iter())
            .map(|row| Row {
                ago: None,
                icon: row.icon,
                name: row.name.clone(),
                urgency: match row.urgency {
                    wire::Urgency::NeedsYou => crate::agents::Urgency::NeedsYou,
                    wire::Urgency::Done => crate::agents::Urgency::Done,
                    wire::Urgency::Working => crate::agents::Urgency::Working,
                    wire::Urgency::Idle | wire::Urgency::Unknown => crate::agents::Urgency::Idle,
                },
                since: row
                    .ago_ms
                    .and_then(|ms| now.checked_sub(Duration::from_millis(ms))),
                detail: row.detail.clone(),
                session: row.session.clone(),
                parent: row.parent.clone(),
                // Only the server draws agent detail in warning colours and
                // shows transcript usage. The window needs a row for its bar.
                usage: None,
                warn: false,
                title: String::new(),
                family: crate::agents::Family {
                    hangs: row.hangs,
                    leads: row.leads,
                    folded: row.folded,
                    heading: row.heading,
                    question: None,
                },
            })
            .collect()
    }

    /// `App::compass_looked`, on the window's own Compass, which reads the same files.
    fn compass_looked(&mut self) -> HashMap<PathBuf, Option<u64>> {
        let compass = &mut self.compass;
        compass.refresh_tracking();
        let seen = (compass.tracking.tracked.iter())
            .map(|t| (t.folder.clone(), compass.tracking.seen(&t.folder)))
            .collect();
        let roots: Vec<PathBuf> = (compass.tracking.tracked.iter())
            .map(|t| t.folder.clone())
            .collect();
        if let Err(e) = compass.look(&roots) {
            self.said
                .borrow_mut()
                .push(format!("Compass couldn't keep when you looked: {e}"));
        }
        self.compass.read();
        seen
    }

    /// All projects belongs to this window. Its tracking file is on the
    /// same machine as the window, like the Compass read by compass_looked.
    fn compass_hit(&mut self, hit: crate::compass_view::Hit) {
        use crate::compass_view::{Hit, folder_name};
        use cellix_review::compass::Kind;
        self.compass.refresh_tracking();
        let change = match hit {
            Hit::AdoptHarness(root) => {
                self.requests
                    .push_back(WorkspaceRequest::AdoptHarness(root));
                return;
            }
            Hit::ManageHarness(root) => {
                self.requests
                    .push_back(WorkspaceRequest::ManageHarness(root));
                return;
            }
            Hit::TrackFolder(root) => self
                .compass
                .track(&root, Kind::Product)
                .map(|folder| Some(format!("Compass tracks {}", folder_name(&folder)))),
            Hit::Track | Hit::TrackResearch => {
                let (kind, what) = if matches!(hit, Hit::TrackResearch) {
                    (Kind::Research, "research")
                } else {
                    (Kind::Product, "a product")
                };
                self.compass.track(&self.root, kind).map(|folder| {
                    Some(format!("Compass tracks {} as {what}", folder_name(&folder)))
                })
            }
            Hit::Untrack(root) => self.compass.untrack(&root).map(|removed| {
                Some(if removed {
                    format!("Compass no longer tracks {}", folder_name(&root))
                } else {
                    "Compass doesn't track this workspace".into()
                })
            }),
            Hit::SwitchKind(root) => {
                let kind = match self.compass.tracked(&root).map(|t| t.kind) {
                    Some(Kind::Product) => Kind::Research,
                    _ => Kind::Product,
                };
                self.compass.set_kind(&root, kind).map(|()| None)
            }
            // The layer handles Open and Manage before calling this method.
            // Project pages receive their input directly in their own App.
            _ => return,
        };
        match change {
            Ok(Some(note)) => self.command(WireCommand::Say(note)),
            Err(e) => self.command(WireCommand::Say(format!(
                "Compass couldn't keep what it tracks: {e}"
            ))),
            Ok(None) => {}
        }
        self.compass.read();
    }

    fn transfer_waiting(&self) -> bool {
        self.facts.transfer
    }

    fn asking_clipboard(&self) -> bool {
        self.reading.is_some()
    }

    /// The server asks for a picture on the clipboard, which a press just asked for: the
    /// terminal is asked what its clipboard holds, if it hands it over.
    fn read_clipboard(&mut self, id: PictureRead) {
        let pressed = self.last_press.filter(|at| at.elapsed() <= READ_WAIT);
        if !self.terminal_clipboard
            || !self.chrome.front
            || !self.blink.focused
            || self.notice.is_some()
            || self.reading.is_some()
            || pressed.is_none()
        {
            self.deliver_picture(id, None);
            return;
        }
        self.reading = pressed.map(|at| (id, at));
        self.changed = true;
        self.terminal
            .push(cellix_term::clipboard::read_request(".", None));
    }

    fn clipboard_answered(&mut self, types: &[String]) -> Option<String> {
        match cellix_term::clipboard::picture(types) {
            Some(mime) => Some(cellix_term::clipboard::read_request(mime, None)),
            None => {
                self.answer_clipboard(None);
                None
            }
        }
    }

    /// Answers the server's read of the clipboard: a picture, or none.
    fn answer_clipboard(&mut self, picture: Option<wire::Picture>) {
        if let Some((id, at)) = self.reading.take() {
            let picture = picture.filter(|p| {
                at.elapsed() <= READ_WAIT
                    && p.mime.starts_with("image/")
                    && p.bytes.len() <= 20 * 1024 * 1024
            });
            self.deliver_picture(id, picture);
        }
    }

    fn deliver_picture(&mut self, read: PictureRead, picture: Option<wire::Picture>) {
        match read {
            PictureRead::Server(id) => self.send(ClientMsg::ClipboardAnswer { id, picture }),
            PictureRead::Comment(number) => {
                let picture = picture
                    .filter(|_| self.chrome.front && self.blink.focused && self.notice.is_none());
                if let Some(state) = self.state.get_mut().as_mut() {
                    let out = state
                        .window
                        .comment_clipboard(&state.replica, number, picture);
                    self.state_out(out);
                    self.changed = true;
                }
            }
        }
    }

    fn paste_picture(&mut self, bytes: &[u8], mime: &str) {
        let picture = wire::Picture {
            mime: mime.to_string(),
            bytes: bytes.to_vec(),
        };
        if self.reading.is_some() {
            self.answer_clipboard(Some(picture));
        } else {
            self.send(ClientMsg::Paste(wire::Paste::Picture(picture)));
        }
    }

    fn follow_look(&mut self, light: bool, background: (u8, u8, u8)) {
        self.display.light = Some(light);
        let rgb = cellix_render::Rgb(background.0, background.1, background.2);
        self.display.background = Some(rgb);
        let chosen = if self.desktop {
            Some("auto")
        } else {
            self.settings.theme.as_deref()
        };
        self.theme = look(chosen, Some(light), Some(background), self.desktop);
        self.send(ClientMsg::Look {
            light,
            background: rgb,
        });
    }

    /// This window goes; the workspace stays. Err only where the workspace's server runs in
    /// this process and what it holds couldn't be written before it goes with it.
    fn detach(&mut self) -> io::Result<()> {
        if self.ended() {
            return Ok(());
        }
        // A server in this process ends with it: it writes what it keeps first, as a
        // window hung up on does, and its sessions run on in their hosts.
        if let Some(core) = self.core.take() {
            // What no host holds ends with this process whatever is asked.
            self.send(ClientMsg::Shutdown {
                keep_sessions: true,
                end_unheld: true,
                expect: None,
            });
            core.borrow_mut().step(Instant::now());
            // It goes with this process whatever it answered: one that refused, for a program
            // of its own or a write that failed, still writes what it holds now, and a write
            // that fails is said (Codex's r4 look at #107, 7).
            let core = core.borrow();
            return if core.ended() {
                Ok(())
            } else {
                core.app().finish_said()
            };
        }
        self.command(WireCommand::Detach);
        // The server keeps the workspace; this end closes, which is what tells it.
        let (_, closed) = wire::Pipe::pair();
        self.conn = closed;
        Ok(())
    }
}

/// The state version this window offers: none with `CELLIX_STATE=off`, which has the server
/// draw its frames, as one from before the state route does (#115 step 6). A unit test's
/// windows take frames unless it asks for state.
fn state_offered() -> u16 {
    #[cfg(test)]
    let on = OFFER_STATE.with(Cell::get) || std::env::var("CELLIX_STATE").as_deref() == Ok("on");
    #[cfg(not(test))]
    let on = std::env::var("CELLIX_STATE").as_deref() != Ok("off");
    if on { wire::state::VERSION } else { 0 }
}

/// `drawn` in `grid`'s place at `grid`'s size, from its top left: what it lacks is `ground`.
fn fit(drawn: &Grid, grid: &mut Grid, ground: Style) {
    let (width, height) = (grid.width(), grid.height());
    if (width, height) == (drawn.width(), drawn.height()) {
        *grid = drawn.clone();
        return;
    }
    let mut parts = drawn.to_parts();
    let mut cells = Grid::new(width, height, ground).to_parts().cells;
    let from = usize::from(parts.width);
    let wide = usize::from(width.min(parts.width));
    for (y, row) in parts.cells.chunks(from.max(1)).enumerate() {
        if y >= usize::from(height) {
            break;
        }
        let at = y * usize::from(width);
        cells[at..at + wide].clone_from_slice(&row[..wide]);
    }
    parts.width = width;
    parts.height = height;
    parts.cells = cells;
    *grid = Grid::from_parts(parts);
}

#[cfg(test)]
thread_local! {
    /// A test's windows on this thread offer state, as a real one does.
    pub(crate) static OFFER_STATE: Cell<bool> = const { Cell::new(false) };
}

/// What a terminal client says first.
fn hello(
    mut display: wire::Display,
    runtime: Option<&str>,
    settings: &crate::settings::Settings,
    state: u16,
) -> ClientMsg {
    display.notify = Some(settings.notify.unwrap_or(true));
    display.keyboard = Some(wire::Keyboard {
        keybindings: settings.keybindings.clone(),
        keymap: settings.keymap.clone(),
        vscode_imported: settings.vscode_imported,
        vscode_found: crate::settings::home()
            .is_some_and(|h| crate::vscode_import::find(&h).is_some()),
        mac: false,
    });
    // Only the embedded Desktop terminal hands over its picture on request.
    // Other terminals still offer pictures in response to a paste.
    let clipboard_read = display.tier == wire::Tier::Desktop;
    ClientMsg::Hello(wire::Hello {
        major: wire::MAJOR,
        minor: wire::MINOR,
        version: env!("CARGO_PKG_VERSION").to_string(),
        client: wire::ClientKind::Terminal,
        runtime: runtime.map(str::to_string),
        display,
        caps: wire::Caps {
            grid_history: true,
            regions: false,
            browser: false,
            bitmaps: true,
            clipboard_read,
            files: false,
            state,
            acks_shown: true,
            // Its layer keeps each button's time and answers from its list (#172).
            list_answers: true,
            // It says which of its workspaces the person sees (`Workspaces::show_seen`).
            covers: true,
        },
    })
}

/// The theme a window draws its chrome in, as `App` works it out: the setting, then the
/// terminal's light or dark where it's `auto`, then its background where they agree.
fn look(
    chosen: Option<&str>,
    light: Option<bool>,
    background: Option<(u8, u8, u8)>,
    desktop: bool,
) -> Theme {
    let mut theme = Theme::named(chosen);
    if chosen.is_none() || chosen == Some("auto") {
        let name = if light == Some(true) { "light" } else { "dark" };
        theme = Theme::named(Some(name));
    }
    if desktop {
        return theme;
    }
    let lit = light == Some(true);
    let agrees = chosen == Some(if lit { "light" } else { "dark" });
    let follows = chosen.is_none() || chosen == Some("auto") || agrees;
    if let Some((r, g, b)) = background.filter(|_| follows) {
        theme = theme.on_background(cellix_render::Rgb(r, g, b));
    }
    theme
}

pub(crate) fn key_input(key: KeyEvent) -> wire::Input {
    wire::Input::Key {
        key: key_out(key.key),
        mods: wire::Mods {
            cmd: key.key == Key::LineStart,
            ..mods_out(key.mods)
        },
        repeat: false,
    }
}

pub(crate) fn key_out(key: Key) -> wire::Key {
    match key {
        Key::Char(c) => wire::Key::Char(c),
        Key::Enter => wire::Key::Enter,
        Key::Tab => wire::Key::Tab,
        Key::BackTab => wire::Key::BackTab,
        Key::Backspace => wire::Key::Backspace,
        Key::Delete => wire::Key::Delete,
        Key::Esc => wire::Key::Esc,
        Key::Left | Key::LineStart => wire::Key::Left,
        Key::Right => wire::Key::Right,
        Key::Up => wire::Key::Up,
        Key::Down => wire::Key::Down,
        Key::Home => wire::Key::Home,
        Key::End => wire::Key::End,
        Key::PageUp => wire::Key::PageUp,
        Key::PageDown => wire::Key::PageDown,
        Key::F(n) => wire::Key::F(n),
        Key::Number(n) => wire::Key::Number(n),
    }
}

pub(crate) fn mods_out(mods: cellix_input::Mods) -> wire::Mods {
    wire::Mods {
        ctrl: mods.ctrl,
        alt: mods.alt,
        shift: mods.shift,
        cmd: false,
    }
}

/// Which status row presses open a layer above the workspace.
pub(crate) fn foot_layer(item: Option<state::window::FootItem>) -> Option<Tab> {
    use state::window::FootItem;
    match item? {
        FootItem::Workspaces => Some(Tab::Workspaces),
        FootItem::Bell => Some(Tab::Notifications),
        _ => None,
    }
}

/// A mouse event as the wire has it: the place with its fractions, kept inside the cell
/// the event names, so the server's `floor` finds the same cell.
pub(crate) fn mouse_out(mouse: MouseEvent, steps: u8) -> wire::Input {
    let inside = |cell: u16, fine: f32, otherwise: f32| {
        if fine.is_finite() && fine.floor() == f32::from(cell) {
            fine
        } else {
            f32::from(cell) + otherwise
        }
    };
    wire::Input::Mouse {
        steps,
        kind: match mouse.kind {
            MouseKind::Left => wire::MouseKind::Left,
            MouseKind::Middle => wire::MouseKind::Middle,
            MouseKind::Right => wire::MouseKind::Right,
            MouseKind::Up => wire::MouseKind::Up,
            MouseKind::Drag => wire::MouseKind::Drag,
            MouseKind::Move => wire::MouseKind::Move,
            MouseKind::ScrollUp => wire::MouseKind::ScrollUp,
            MouseKind::ScrollDown => wire::MouseKind::ScrollDown,
            MouseKind::ScrollLeft => wire::MouseKind::ScrollLeft,
            MouseKind::ScrollRight => wire::MouseKind::ScrollRight,
        },
        x: inside(mouse.x, mouse.fine_x, 0.0),
        y: inside(mouse.y, mouse.fine_y, 0.5),
        mods: mods_out(mouse.mods),
    }
}

fn tab_out(tab: Tab) -> wire::AboveTab {
    match tab {
        Tab::Workspaces => wire::AboveTab::Workspaces,
        Tab::Projects => wire::AboveTab::Projects,
        Tab::Notifications => wire::AboveTab::Notifications,
        Tab::Machine => wire::AboveTab::Machine,
    }
}

fn tab_in(tab: wire::AboveTab) -> Option<Tab> {
    match tab {
        wire::AboveTab::Workspaces => Some(Tab::Workspaces),
        wire::AboveTab::Projects => Some(Tab::Projects),
        wire::AboveTab::Notifications => Some(Tab::Notifications),
        wire::AboveTab::Machine => Some(Tab::Machine),
        wire::AboveTab::Unknown => None,
    }
}

/// What a server asks of the window, as the window's own request.
pub(crate) fn request_in(ask: wire::WorkspaceAsk) -> Option<WorkspaceRequest> {
    use wire::WorkspaceAsk as Ask;
    Some(match ask {
        Ask::Open(root) => WorkspaceRequest::Open(root.into()),
        Ask::SetupHarness(root) => WorkspaceRequest::SetupHarness(root.into()),
        Ask::AdoptHarness(root) => WorkspaceRequest::AdoptHarness(root.into()),
        Ask::ManageHarness(root) => WorkspaceRequest::ManageHarness(root.into()),
        Ask::ScheduleBrief(root, revision, ids) => {
            WorkspaceRequest::ScheduleBrief(root.into(), revision, ids)
        }
        Ask::OpenAndStart(root, program) => WorkspaceRequest::OpenAndStart(root.into(), program),
        Ask::Next => WorkspaceRequest::Next,
        Ask::Previous => WorkspaceRequest::Previous,
        Ask::Attend(root, key) => WorkspaceRequest::Attend(root.into(), key),
        Ask::Dismiss(root, key) => WorkspaceRequest::Dismiss(root.into(), key),
        Ask::ClearFinished => WorkspaceRequest::ClearFinished,
        Ask::Above(tab) => WorkspaceRequest::Above(tab_in(tab)?),
        Ask::Unknown => return None,
    })
}

fn kind_in(kind: wire::InboxKind) -> Option<crate::inbox::Kind> {
    use crate::inbox::Kind;
    Some(match kind {
        wire::InboxKind::Permission => Kind::Permission,
        wire::InboxKind::Plan => Kind::Plan,
        wire::InboxKind::Finished => Kind::Finished,
        wire::InboxKind::Reply => Kind::Reply,
        wire::InboxKind::TestFailed => Kind::TestFailed,
        wire::InboxKind::Context => Kind::Context,
        wire::InboxKind::Compass => Kind::Compass,
        wire::InboxKind::Clash => Kind::Clash,
        wire::InboxKind::Question => Kind::Question,
        wire::InboxKind::Unknown => return None,
    })
}

fn kind_out(kind: crate::inbox::Kind) -> wire::InboxKind {
    use crate::inbox::Kind;
    match kind {
        Kind::Permission => wire::InboxKind::Permission,
        Kind::Plan => wire::InboxKind::Plan,
        Kind::Finished => wire::InboxKind::Finished,
        Kind::Reply => wire::InboxKind::Reply,
        Kind::TestFailed => wire::InboxKind::TestFailed,
        Kind::Context => wire::InboxKind::Context,
        Kind::Compass => wire::InboxKind::Compass,
        Kind::Clash => wire::InboxKind::Clash,
        Kind::Question => wire::InboxKind::Question,
    }
}

fn target_in(target: &wire::InboxTarget) -> Option<crate::inbox::Target> {
    use crate::inbox::Target;
    Some(match target {
        wire::InboxTarget::Session(name) => Target::Session(name.clone()),
        wire::InboxTarget::Plan => Target::Plan,
        wire::InboxTarget::Thread(n) => Target::Thread(*n),
        wire::InboxTarget::Tests => Target::Tests,
        wire::InboxTarget::Compass => Target::Compass,
        wire::InboxTarget::Unknown => return None,
    })
}

fn target_out(target: &crate::inbox::Target) -> wire::InboxTarget {
    use crate::inbox::Target;
    match target {
        Target::Session(name) => wire::InboxTarget::Session(name.clone()),
        Target::Plan => wire::InboxTarget::Plan,
        Target::Thread(n) => wire::InboxTarget::Thread(*n),
        Target::Tests => wire::InboxTarget::Tests,
        Target::Compass => wire::InboxTarget::Compass,
    }
}

fn waiting_in(item: &wire::InboxItem, now: Instant) -> Option<Waiting> {
    Some(Waiting {
        occurrence: item.occurrence,
        kind: kind_in(item.kind)?,
        key: item.key.clone(),
        title: item.title.clone(),
        detail: item.detail.clone(),
        since: now
            .checked_sub(Duration::from_millis(item.ago_ms))
            .unwrap_or(now),
        target: target_in(&item.target)?,
    })
}

fn listed_out(row: &Listed, at: Instant, minor: u16) -> wire::InboxItem {
    let item = &row.item;
    wire::InboxItem {
        kind: kind_out(item.kind).for_minor(minor),
        key: item.key.clone(),
        title: item.title.clone(),
        detail: item.detail.clone(),
        ago_ms: u64::try_from(at.saturating_duration_since(item.since).as_millis())
            .unwrap_or(u64::MAX),
        target: target_out(&item.target),
        answerable: row.answerable,
        folder: row.root.display().to_string(),
        place: row.place.clone(),
        here: row.here,
        occurrence: item.occurrence,
        // A shared row never carries a request to another server: only the window's own
        // workspace answers it (#172, codex-106's 5).
        words: Vec::new(),
        allow_once: false,
        reject_once: false,
    }
}

#[cfg(test)]
mod tests {
    /// Asked for the Machine tab, a window from before it reads a tab it doesn't know, and
    /// does nothing: it keeps the page it has.
    #[test]
    fn a_tab_this_window_does_not_know_leaves_its_page_as_it_is() {
        /// The tabs as a window had them before 1.47.
        #[derive(Debug, PartialEq, serde::Deserialize)]
        enum OlderTab {
            Workspaces,
            Projects,
            Notifications,
            #[serde(other)]
            Unknown,
        }
        #[derive(serde::Deserialize)]
        enum OlderAsk {
            Above(OlderTab),
        }
        let ask = cellix_wire::WorkspaceAsk::Above(cellix_wire::AboveTab::Machine);
        let bytes = cellix_wire::encode(&ask).unwrap();
        let OlderAsk::Above(tab) = cellix_wire::decode(&bytes).unwrap();
        assert_eq!(tab, OlderTab::Unknown);
        let ask = cellix_wire::WorkspaceAsk::Above(cellix_wire::AboveTab::Unknown);
        assert!(super::request_in(ask).is_none());
    }

    use super::*;

    /// A terminal window that offers state (#115) draws the workspace from its data: the file
    /// shows from the lines the server sent, a typed letter shows before the server answers
    /// and reaches the server's buffer, and the server draws no frame for this window.
    /// A terminal window that offers state, on an in-process server with `notes.txt` open
    /// holding `text`.
    fn state_window(text: &str) -> (tempfile::TempDir, Rc<RefCell<crate::server::Core>>, Space) {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), text).unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.open(&root.join("notes.txt")).unwrap();
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        OFFER_STATE.with(|offer| offer.set(true));
        let remote = Remote::in_process(core.clone(), &display);
        OFFER_STATE.with(|offer| offer.set(false));
        (dir, core, Space::Remote(Box::new(remote.unwrap())))
    }

    fn before_first_compass(tracked: bool, intervene: impl FnOnce(&mut Space), opens: bool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let mut app = App::new(root.clone(), (160, 48));
        if tracked {
            app.state_compass_press(cellix_wire::compass::Press::Track { research: false })
                .unwrap();
        }
        let mut core = crate::server::Core::new(app, None);
        let (server, client) = wire::Pipe::pair();
        let display = wire::Display {
            cols: 160,
            rows: 48,
            ..Default::default()
        };
        OFFER_STATE.with(|offer| offer.set(true));
        let remote = Remote::over(client, root.clone(), display, None);
        OFFER_STATE.with(|offer| offer.set(false));
        let mut space = Space::Remote(Box::new(remote));
        space.open_project_compass(root.clone(), false);
        intervene(&mut space);
        core.connect(server).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            core.step(Instant::now());
            space.poll();
            let Space::Remote(remote) = &space else {
                unreachable!()
            };
            if let Some(state) = remote
                .state
                .borrow()
                .as_ref()
                .filter(|s| s.replica.compass.is_some())
            {
                if opens {
                    let page = state
                        .window
                        .compass
                        .page
                        .as_ref()
                        .expect("the selected Brief");
                    assert_eq!(page.project.as_ref(), Some(&root));
                } else {
                    assert!(state.window.compass.page.is_none());
                }
                if !tracked {
                    assert_eq!(
                        state.window.said.as_deref(),
                        Some("This project is no longer tracked")
                    );
                }
                assert!(remote.pending_compass.is_none());
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the first snapshot never arrived"
            );
        }
    }

    #[test]
    fn a_project_chosen_before_its_workspaces_first_snapshot_opens_in_compass() {
        before_first_compass(true, |_| {}, true);
    }

    #[test]
    fn a_press_before_the_first_snapshot_cancels_the_compass_open() {
        before_first_compass(
            true,
            |s| s.handle(Event::Key(KeyEvent::plain(Key::Left))),
            false,
        );
    }

    #[test]
    fn another_page_before_the_first_snapshot_cancels_the_compass_open() {
        before_first_compass(true, |s| s.run(Command::ShowMachine), false);
    }

    #[test]
    fn an_open_in_compass_cannot_survive_its_connection() {
        before_first_compass(
            true,
            |s| {
                let Space::Remote(remote) = s else {
                    unreachable!()
                };
                remote.link_lost();
            },
            false,
        );
    }

    #[test]
    fn a_project_missing_from_the_first_reading_says_so_instead_of_opening_a_preview() {
        before_first_compass(false, |_| {}, false);
    }

    /// A remote workspace's card names what its Stop would end as its server says it: a job
    /// started there, and then a helper, each make it another card, so a press on the card
    /// drawn before takes nothing. Its cut of the server's token is what a window in the
    /// server's own process reads, so a token of another shape fails here rather than names
    /// nothing (claude-1 on #107, 9).
    #[cfg(unix)]
    #[test]
    fn a_remote_cards_stop_goes_by_what_its_server_says_it_would_end() {
        use crate::above::CardRow;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        // A lead of the folder's team, whose helper comes later.
        app.team_member_for_test("lead", None);
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let remote = Remote::in_process(core.clone(), &display).unwrap();
        let mut space = Space::Remote(Box::new(remote));
        // The card once the window has heard what the server would end now.
        let card_now = |space: &mut Space, step: &str| {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                space.poll();
                let want = core.borrow_mut().stop_ends_for_client(0);
                let card = space.above_card(0, true);
                if card.stops.as_deref() == Some(want.as_str()) {
                    return card;
                }
                assert!(
                    Instant::now() < deadline,
                    "{step}: the card never named what its server would end, {want}: {:?}, from {:?}",
                    card.stops,
                    match space {
                        Space::Remote(remote) => remote.summary.quit.stop.clone(),
                        Space::Local(_) => None,
                    }
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let drawn = card_now(&mut space, "at first");
        let named = CardRow::of(&drawn);
        assert!(named.in_cards(std::slice::from_ref(&drawn)).is_some());
        let argv = ["sh", "-c", "sleep 60"].map(String::from);
        (core.borrow_mut().app_mut()).start_session("job", &argv, &[], &root);
        let after_job = card_now(&mut space, "after the job");
        assert!(
            named.in_cards(std::slice::from_ref(&after_job)).is_none(),
            "a job came: the card drawn before takes no Stop"
        );
        let named = CardRow::of(&after_job);
        (core.borrow_mut().app_mut()).team_member_for_test("reviewer", Some("lead"));
        let after_helper = card_now(&mut space, "after the helper");
        assert!(
            (core.borrow().app().stop_set().iter()).any(|name| name == "reviewer"),
            "the helper runs"
        );
        assert!(
            named
                .in_cards(std::slice::from_ref(&after_helper))
                .is_none(),
            "a helper came: the card drawn before takes no Stop"
        );
        core.borrow_mut().app_mut().stop_sessions();
    }

    fn drawn(space: &Space) -> String {
        let mut grid = Grid::new(80, 20, Style::default());
        space.draw(&mut grid);
        crate::server::state_harness::text_of(&grid)
    }

    /// Polls until the window shows `words`.
    fn until_drawn(space: &mut Space, words: &str) {
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        while !drawn(space).contains(words) {
            assert!(Instant::now() < deadline, "no {words:?}: {}", drawn(space));
            space.poll();
        }
    }

    /// A frame window's key answers the question only once the window has presented it:
    /// the server's Save question taken in but not on the screen yet answers no n, since the
    /// window acknowledges a frame as it presents it; presented, n answers Don't Save
    /// (Codex's batch 8 review, 3).
    #[test]
    fn a_question_taken_in_answers_only_once_presented() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), "one\n").unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.open(&root.join("notes.txt")).unwrap();
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let remote = Remote::in_process(core.clone(), &display).unwrap();
        let mut space = Space::Remote(Box::new(remote));
        // Polls a while, presenting what it took in where `present`, as the terminal does.
        let settle = |space: &mut Space, present: bool| {
            for _ in 0..20 {
                space.poll();
                if present {
                    space.presented();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        settle(&mut space, true);
        space.handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
        settle(&mut space, true);
        assert!(drawn(&space).contains("xone"), "{}", drawn(&space));
        space.handle(Event::Key(KeyEvent::ctrl('w')));
        settle(&mut space, false);
        assert!(drawn(&space).contains("Save changes"), "{}", drawn(&space));
        space.handle(Event::Key(KeyEvent::plain(Key::Char('n'))));
        settle(&mut space, false);
        assert!(
            core.borrow().app().asking(),
            "answered before it was presented"
        );
        settle(&mut space, true);
        space.handle(Event::Key(KeyEvent::plain(Key::Char('n'))));
        settle(&mut space, true);
        assert!(
            !core.borrow().app().asking(),
            "n answers once it's presented"
        );
        assert!(!drawn(&space).contains("xone"), "Don't Save closed it");
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "one\n"
        );
    }

    /// A frame that's only credited back shows nothing: one taken in or on its way as the window
    /// is resized, or one lost to a bad delta while an older one is held. A command then answers
    /// for the change shown before, never for the one in that frame, until a frame with it is
    /// presented (codex-review on ada17e45f, 1 and 5).
    #[test]
    fn a_frame_only_credited_back_shows_no_change() {
        for way in ["taken", "on its way", "lost"] {
            let dir = tempfile::tempdir().unwrap();
            let root = dunce::canonicalize(dir.path()).unwrap();
            let path = root.join("notes.txt");
            std::fs::write(&path, "notes\n").unwrap();
            let app = App::new(root, (100, 30));
            let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
            let display = wire::Display {
                cols: 100,
                rows: 30,
                ..wire::Display::default()
            };
            let remote = Remote::in_process(core.clone(), &display).unwrap();
            let mut space = Space::Remote(Box::new(remote));
            let turns = |space: &mut Space, present: bool| {
                for _ in 0..20 {
                    space.poll();
                    if present {
                        space.presented();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            // Till the window has a frame with `words`, presented or not.
            let until = |space: &mut Space, present: bool, words: &str| {
                let deadline = Instant::now() + std::time::Duration::from_secs(30);
                while !drawn(space).contains(words) {
                    assert!(
                        Instant::now() < deadline,
                        "{way}: {words}: {}",
                        drawn(space)
                    );
                    turns(space, present);
                }
                turns(space, present);
            };
            // A pointer that moves after it has the server draw, as an agent's own call does.
            let moves = |space: &mut Space| {
                space.handle(Event::Mouse(cellix_input::MouseEvent {
                    kind: cellix_input::MouseKind::Move,
                    x: 60,
                    y: 20,
                    fine_x: 60.5,
                    fine_y: 20.5,
                    mods: cellix_input::Mods::default(),
                }));
            };
            let propose = |space: &mut Space, text: &str| {
                let answer = core.borrow_mut().app_mut().propose_for_test(&path, text);
                moves(space);
                answer
            };
            turns(&mut space, true);
            let _first = propose(&mut space, "first\n");
            until(&mut space, true, "first");
            let second = match way {
                "taken" => {
                    let second = propose(&mut space, "second\n");
                    until(&mut space, false, "second");
                    space.handle(Event::Resize(90, 28));
                    second
                }
                "on its way" => {
                    let second = propose(&mut space, "second\n");
                    let made = core.borrow().grid_draws();
                    while core.borrow().grid_draws() == made {
                        core.borrow_mut().step_in_window(Instant::now(), false);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    space.handle(Event::Resize(90, 28));
                    second
                }
                _ => {
                    // Presented with input waiting, and held.
                    core.borrow_mut().app_mut().say("said since");
                    moves(&mut space);
                    let deadline = Instant::now() + std::time::Duration::from_secs(30);
                    let held = loop {
                        assert!(Instant::now() < deadline, "no frame to hold");
                        turns(&mut space, false);
                        if let Some(held) = space.take_unacked() {
                            break held;
                        }
                    };
                    space.hold(held);
                    let second = propose(&mut space, "second\n");
                    if let Space::Remote(remote) = &mut space {
                        remote.seq += 100;
                    }
                    until(&mut space, false, "second");
                    space.acknowledge_held();
                    second
                }
            };
            turns(&mut space, false);
            space.run(Command::AcceptProposal);
            turns(&mut space, false);
            assert!(second.try_recv().is_err(), "{way}: accepted unseen");
            until(&mut space, true, "second");
            space.run(Command::AcceptProposal);
            turns(&mut space, true);
            assert_eq!(
                second.try_recv().unwrap(),
                ["FILE_SAVED", "second\n"],
                "{way}"
            );
        }
    }

    /// A frame held goes with the link it came by: the next numbers its own from one, and would
    /// take the old number for frames it hasn't sent (claude-1 on b5b3bd992, 3).
    #[test]
    fn a_held_frame_is_not_acknowledged_to_another_link() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(dunce::canonicalize(dir.path()).unwrap(), (80, 20));
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let mut space = Space::Remote(Box::new(Remote::in_process(core, &display).unwrap()));
        let held = |space: &Space| match space {
            Space::Remote(remote) => remote.presented,
            Space::Local(_) => None,
        };
        for seq in [7, 9, 8] {
            space.hold(seq);
        }
        assert_eq!(held(&space), Some(9), "the highest");
        if let Space::Remote(remote) = &mut space {
            remote.link_lost();
        }
        assert_eq!(held(&space), None);
        space.hold(1);
        assert_eq!(held(&space), Some(1), "the next link's own");
        space.acknowledge_held();
        assert_eq!(held(&space), None);
    }

    /// A server in this process is given its turn as soon as a frame is presented: read only
    /// with the next press, the acknowledgement started a card's wait at that press, which
    /// was refused every time (0.39.2's CI).
    #[test]
    fn a_server_in_this_process_reads_an_acknowledgement_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(dunce::canonicalize(dir.path()).unwrap(), (80, 20));
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let mut space = Space::Remote(Box::new(Remote::in_process(core, &display).unwrap()));
        if let Space::Remote(remote) = &mut space {
            remote.next = None;
        }
        space.acknowledge(1);
        assert!(
            space
                .update_deadline()
                .is_some_and(|at| at <= Instant::now()),
            "the server's turn is due now"
        );
    }

    /// A workspace behind takes frames it never presents; resized, it gives their credit back
    /// with its resize, so the server sends one at the new size, and shown again it isn't left
    /// waiting on a frame that never comes (Codex's final recheck, 5).
    /// A terminal whose workspace's server runs in it goes, and the server goes with it
    /// whatever it answers: a program of the server's own, which refuses a keep-running end,
    /// never leaves the unsaved edits unwritten (Codex's r4 look at #107, 7).
    #[test]
    #[cfg(unix)]
    fn an_in_process_server_writes_its_edits_when_its_terminal_goes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), "one\n").unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.restore_state();
        app.open(&root.join("notes.txt")).unwrap();
        let job = ["sh".to_string(), "-c".into(), "sleep 30".into()];
        app.start_session("job", &job, &[], &root);
        assert_eq!(
            app.unhosted(),
            vec!["job".to_string()],
            "a program of its own"
        );
        let state = crate::hold::folder_of(&root).join("state.json");
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let remote = Remote::in_process(core.clone(), &display).unwrap();
        let mut space = Space::Remote(Box::new(remote));
        core.borrow_mut()
            .app_mut()
            .handle(Event::Key(KeyEvent::plain(Key::Char('X'))));
        let finished = space.finish();
        core.borrow_mut().app_mut().stop_sessions();
        finished.unwrap();
        let kept = std::fs::read_to_string(&state).unwrap_or_default();
        assert!(kept.contains("Xone"), "the edit is on disk: {kept}");
    }

    #[test]
    fn a_workspace_behind_resized_gets_a_frame_at_its_new_size() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("notes.txt"), "one\n").unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.open(&root.join("notes.txt")).unwrap();
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = wire::Display {
            cols: 80,
            rows: 20,
            ..wire::Display::default()
        };
        let remote = Remote::in_process(core.clone(), &display).unwrap();
        let mut space = Space::Remote(Box::new(remote));
        let fits = |space: &Space| matches!(space, Space::Remote(r) if r.frame_fits());
        // Behind: frames taken as the server types, none presented.
        for letter in "abcdef".chars() {
            core.borrow_mut()
                .app_mut()
                .handle(Event::Key(KeyEvent::plain(Key::Char(letter))));
            for _ in 0..10 {
                space.poll();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        space.handle(Event::Resize(90, 24));
        // In front again: presented whenever what it has fits, as the terminal does.
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while !fits(&space) {
            space.poll();
            assert!(Instant::now() < deadline, "no frame at the new size came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The client itself intercepts Quit before handing keys to the window.
    #[test]
    fn a_state_client_quits_from_the_project_search_box() {
        let (_dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        let mut open = KeyEvent::ctrl('f');
        open.mods.shift = true;
        space.handle(Event::Key(open));
        until_drawn(&mut space, "SEARCH");
        space.handle(Event::Paste("two".into()));
        until_drawn(&mut space, "1 result in 1 file");
        space.handle(Event::Key(KeyEvent::ctrl('q')));
        assert!(space.asking(), "the search field swallowed Quit");
    }

    /// A state window's foot has the frame route's items, and the client acts on those that
    /// are its own: the bell and Workspaces open the bar's layer, as a frame window's server
    /// asks it to, and Quit asks to quit (#153).
    #[test]
    fn a_state_window_reserves_the_same_status_rows_as_a_frame() {
        let (dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        let frame = App::new(dunce::canonicalize(dir.path()).unwrap(), (80, 20));
        let full = space.status_full_room();
        assert!(full > 80, "the details need their own row at 80 columns");
        assert_eq!(full, frame.status_full_room());
    }

    /// So the bar's tip goes once its button has opened the folder finder.
    #[test]
    fn a_state_window_says_when_its_palette_is_open() {
        let (_dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        assert!(!space.overlay_is_open());
        space.handle(Event::Key(KeyEvent::ctrl('p')));
        assert!(space.overlay_is_open());
    }

    #[test]
    fn a_state_windows_foot_opens_the_bars_layer_and_quits() {
        let (_dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        let window = |space: &Space| match space {
            Space::Remote(remote) => {
                let state = remote.state.borrow();
                let window = &state.as_ref().unwrap().window;
                (window.size.1 - 1, *window.foot_spots())
            }
            Space::Local(_) => unreachable!(),
        };
        let (y, spots) = window(&space);
        let press = |space: &mut Space, (at, end): (u16, u16)| {
            let x = (at + end) / 2;
            space.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Left,
                x,
                y,
                fine_x: f32::from(x) + 0.5,
                fine_y: f32::from(y) + 0.5,
                mods: Default::default(),
            }));
        };
        let bell = space
            .status_bell()
            .expect("the bell on a state window's foot");
        let workspaces = (space.status_workspaces()).expect("Workspaces on a state window's foot");
        assert!(
            workspaces.1 <= bell.0,
            "Workspaces {workspaces:?} before the bell {bell:?}"
        );
        assert_eq!(space.status_tail(), Some(workspaces.0));
        press(&mut space, bell);
        assert!(
            matches!(
                space.take_workspace_request(),
                Some(WorkspaceRequest::Above(Tab::Notifications))
            ),
            "the bell opens what waits"
        );
        press(&mut space, workspaces);
        assert!(matches!(
            space.take_workspace_request(),
            Some(WorkspaceRequest::Above(Tab::Workspaces))
        ));
        assert!(!space.asking());
        let quit = spots.quit.expect("Quit on a state window's foot").1;
        press(&mut space, quit);
        assert!(space.asking(), "Quit asks the server to quit");
    }

    /// While the workspace's server is stopped, the bar offers what works with no server:
    /// Quit, where it stands on the live bar, quitting this window as the Quit key does, with
    /// Restart Workspace on the notice above it. Settings, which a server opens, isn't
    /// offered; the machine's name keeps clear of Quit. On both routes: a state window's and a frame
    /// window's (#158).
    #[test]
    fn a_stopped_servers_bar_offers_quit_and_not_settings() {
        let check = |space: &mut Space, route: &str| {
            let Space::Remote(remote) = space else {
                unreachable!()
            };
            remote.notice = Some(Notice::Stopped("It stopped again".to_string()));
            let (width, height) = remote.size();
            let mut grid = Grid::new(width, height, remote.theme.activity);
            remote.draw(&mut grid);
            let foot = grid.row_text(height - 1);
            assert!(foot.contains("Server stopped"), "{route}: {foot}");
            assert!(foot.contains("Quit"), "{route}: no Quit in {foot:?}");
            assert!(!grid.text().contains("Settings"), "{route}: {foot}");
            // The same words for the same action as the version notice's (the tour's review).
            assert!(grid.text().contains("Restart Workspace"), "{route}");
            let cell = crate::app::quit_cell((width, height)).expect("room for Quit");
            let tail = space
                .status_tail()
                .expect("Quit's place, which the name keeps clear of");
            assert!(
                tail <= cell.x,
                "{route}: the items start at {tail}, Quit at {}",
                cell.x
            );
            let x = cell.x + cell.w / 2;
            let press = |kind| {
                Event::Mouse(MouseEvent {
                    kind,
                    x,
                    y: cell.y,
                    fine_x: f32::from(x) + 0.5,
                    fine_y: f32::from(cell.y) + 0.5,
                    mods: Default::default(),
                })
            };
            space.handle(press(MouseKind::Left));
            let Space::Remote(remote) = space else {
                unreachable!()
            };
            assert!(remote.quit, "{route}: a press on Quit quits the window");
        };

        let (_dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        check(&mut space, "state");

        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = wire::Pipe::pair();
        let display = wire::Display {
            cols: 120,
            rows: 32,
            ..Default::default()
        };
        let remote = Remote::over(client, dir.path().to_owned(), display, None);
        check(&mut Space::Remote(Box::new(remote)), "frames");
    }

    #[test]
    fn the_server_notice_clears_the_code_on_each_side_of_the_card() {
        let (_dir, _core, space) = state_window("one\n");
        let Space::Remote(remote) = space else {
            unreachable!()
        };
        let (w, h) = remote.size();
        let mut grid = Grid::new(w, h, remote.theme.text);
        for y in 0..h {
            grid.put_str(0, y, &"z".repeat(w as usize), remote.theme.text, w);
        }
        remote.draw_notice(
            &mut grid,
            &Notice::Stopped("It stopped again".into()),
            &mut NoticeActions::default(),
        );
        let left = (w - NOTICE_WIDTH) / 2;
        let right = left + NOTICE_WIDTH;
        let row = (0..h)
            .find(|y| grid.row_text(*y).contains("It stopped again"))
            .unwrap();
        for x in [left - 1, right] {
            assert_eq!(grid.cell(x, row).symbol.as_str(), " ");
        }
        assert_eq!(grid.cell(left - 2, row).symbol.as_str(), "z");
        assert_eq!(grid.cell(right + 1, row).symbol.as_str(), "z");
    }

    #[test]
    fn a_terminal_offering_state_draws_the_file_and_types_into_it() {
        use crate::server::state_harness::buffer_text;
        let (_dir, core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        assert_eq!(core.borrow().state_clients(), 1);
        // What the terminal's own loop asks before it shows a whole frame (Codex's batch 1
        // review, 1): a window drawn from data has no frame to wait for.
        assert!(matches!(&space, Space::Remote(remote) if remote.frame_fits()));
        let deadline = Instant::now() + std::time::Duration::from_secs(60);

        space.handle(Event::Key(KeyEvent::plain(Key::Char('X'))));
        assert!(drawn(&space).contains("Xone"), "{}", drawn(&space));
        while buffer_text(&core.borrow(), "notes.txt") != "Xone\ntwo\n" {
            assert!(
                Instant::now() < deadline,
                "{}",
                buffer_text(&core.borrow(), "notes.txt")
            );
            space.poll();
        }
        space.poll();
        assert!(drawn(&space).contains("Xone"), "{}", drawn(&space));
        assert_eq!(core.borrow().grid_draws(), 0);
    }

    /// The wheel over a window drawn from data scrolls that window's pane, which then watches
    /// the lines it shows, rather than going to the server's own view (Codex's batch 1
    /// review, 5).
    #[test]
    fn the_wheel_scrolls_a_state_window_itself() {
        let text: String = (1..=200).map(|n| format!("row {n}\n")).collect();
        let (_dir, _core, mut space) = state_window(&text);
        until_drawn(&mut space, "row 5");
        let wheel = Event::Mouse(MouseEvent {
            // Over the file, after the tree at the left.
            kind: MouseKind::ScrollDown,
            x: 50,
            y: 8,
            fine_x: 50.5,
            fine_y: 8.5,
            mods: Default::default(),
        });
        // Twenty steps of three lines, as fast as a wheel turns, so they go as one batch.
        for _ in 0..20 {
            space.handle(wheel.clone());
        }
        space.poll();
        until_drawn(&mut space, "row 70");
    }

    /// A state window takes the pointer's moves itself, so it says the pointer's shape, as a
    /// frame window's server does: the terminal sets it by OSC 22 as it does a frame's.
    #[test]
    fn a_state_window_says_its_pointer_over_the_file_and_the_tree() {
        let text: String = (1..=20).map(|n| format!("row {n}\n")).collect();
        let (_dir, _core, mut space) = state_window(&text);
        until_drawn(&mut space, "row 5");
        let moved = |space: &mut Space, x: u16, y: u16| {
            space.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Move,
                x,
                y,
                fine_x: f32::from(x) + 0.5,
                fine_y: f32::from(y) + 0.5,
                mods: Default::default(),
            }));
            space.pointer()
        };
        // Over the file, after the tree at the left, then over the tree's rows.
        assert_eq!(moved(&mut space, 50, 4), "text", "{}", drawn(&space));
        assert_eq!(moved(&mut space, 3, 2), "pointer", "{}", drawn(&space));
    }

    /// Typing just after the window is made shorter lands where the caret is, scrolled
    /// down a file: the restart PTY test lost "small " typed after its resize now and then.
    #[test]
    fn typing_after_a_resize_lands_at_the_caret() {
        use crate::server::state_harness::buffer_text;
        let text: String = (1..=80).map(|n| format!("row {n}\n")).collect();
        let (_dir, core, mut space) = state_window(&text);
        until_drawn(&mut space, "row 5");
        for _ in 0..40 {
            space.handle(Event::Key(KeyEvent::plain(Key::Down)));
        }
        for c in "kept ".chars() {
            space.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        space.handle(Event::Resize(70, 12));
        for c in "small ".chars() {
            space.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        while !buffer_text(&core.borrow(), "notes.txt").contains("kept small row 41") {
            assert!(Instant::now() < deadline, "{}", drawn(&space));
            space.poll();
        }
    }

    /// A state window whose server is replaced by one that draws frames only (one with
    /// `CELLIX_STATE=off`, or a Cellix from before #115) draws the new server's frames and
    /// sends it the person's keys as input. It carried its whole state client across, which
    /// went on drawing the old replica and sent the keys as actions no one took, so the
    /// rollback to frames didn't work (batch 5's review, 10).
    #[test]
    #[cfg(unix)]
    fn a_state_window_reconnected_to_a_frames_only_server_draws_its_frames() {
        let (dir, _core, mut space) = state_window("one\ntwo\n");
        until_drawn(&mut space, "two");
        let Space::Remote(remote) = &mut space else {
            unreachable!()
        };
        // The new server, as `reach` hands it over: welcomed, and no state started.
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut server = wire::Stream::<ServerMsg, ClientMsg>::new(
            theirs.try_clone().unwrap(),
            theirs,
            wire::StreamOptions::default(),
        );
        let welcome = ServerMsg::Welcome(wire::Welcome {
            major: wire::MAJOR,
            minor: wire::MINOR,
            version: env!("CARGO_PKG_VERSION").into(),
            runtime: "b".repeat(32),
            view: 2,
            folder: dir.path().display().to_string(),
        });
        let (send, receive) = std::sync::mpsc::channel();
        send.send(Ok(crate::server::Reached {
            socket: ours,
            answer: Vec::new(),
            said: welcome,
        }))
        .unwrap();
        remote.connecting = Some(receive);
        remote.poll();
        // Its first frame, unlike anything the old server's state showed.
        let (cols, rows) = remote.size();
        let mut next = Grid::new(cols, rows, remote.theme.activity);
        next.label(0, 0, "Drawn by the new server", remote.theme.status, cols);
        let mut sent = wire::ledger::Sent::new(remote.display.link);
        let (frame, _) = wire::grid::Sender::new()
            .frame(&next, None, &mut sent)
            .unwrap();
        wire::Conn::send(&mut server, &ServerMsg::Frame(frame)).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        loop {
            remote.poll();
            let mut shown = Grid::new(cols, rows, Style::default());
            remote.draw(&mut shown);
            if shown.text().contains("Drawn by the new server") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "the old state still drawn: {}",
                crate::server::state_harness::text_of(&shown)
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        remote.handle(Event::Key(KeyEvent::plain(Key::Char('X'))));
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        loop {
            match server.recv_timeout(std::time::Duration::from_millis(100)) {
                Some(ClientMsg::Input(wire::Input::Key { key, .. })) => {
                    assert_eq!(key, wire::Key::Char('X'));
                    break;
                }
                Some(ClientMsg::Act(act)) => panic!("the key went as an action: {act:?}"),
                _ => {}
            }
            assert!(
                Instant::now() < deadline,
                "the key never reached the server"
            );
        }
    }

    /// A state window reconnecting carries where it stood only when both servers send a
    /// pathless tab's path empty, from 1.22: one before sends its title there, so a place kept
    /// on it could be found again in a real file of that name, and one kept elsewhere could
    /// be found in its titles (batch 6's review, 10).
    #[test]
    #[cfg(unix)]
    fn a_state_windows_place_is_carried_only_between_servers_from_1_22() {
        let carried = |old: u16, new: u16| {
            let (dir, _core, mut space) = state_window("one\ntwo\n");
            until_drawn(&mut space, "two");
            let Space::Remote(remote) = &mut space else {
                unreachable!()
            };
            if let Some(welcome) = remote.welcome.as_mut() {
                welcome.minor = old;
            }
            let (ours, _theirs) = std::os::unix::net::UnixStream::pair().unwrap();
            let welcome = ServerMsg::Welcome(wire::Welcome {
                major: wire::MAJOR,
                minor: new,
                version: env!("CARGO_PKG_VERSION").into(),
                runtime: "b".repeat(32),
                view: 2,
                folder: dir.path().display().to_string(),
            });
            let (send, receive) = std::sync::mpsc::channel();
            send.send(Ok(crate::server::Reached {
                socket: ours,
                answer: Vec::new(),
                said: welcome,
            }))
            .unwrap();
            remote.connecting = Some(receive);
            remote.poll();
            assert_eq!(remote.welcome.as_ref().map(|w| w.minor), Some(new));
            remote.kept.is_some()
        };
        assert!(carried(22, 22), "between two from 1.22 it goes on");
        assert!(carried(wire::MINOR, wire::MINOR));
        assert!(!carried(21, 22), "kept on a server before 1.22");
        assert!(!carried(22, 16), "to a server before 1.22");
    }

    /// A window says whether it's covered only to a server from 1.44, once it has welcomed
    /// it, and keeps as said only what it sent: a server before, or none yet, is told nothing,
    /// and the next that knows the word is (#185, codex-106 on a4eb92de).
    #[test]
    fn covered_is_said_only_to_a_server_from_1_44() {
        let (_dir, mut server, mut space) = terminal_link();
        let Space::Remote(remote) = &mut space else {
            unreachable!()
        };
        let welcome = |minor: u16| wire::Welcome {
            major: wire::MAJOR,
            minor,
            version: env!("CARGO_PKG_VERSION").into(),
            runtime: "b".repeat(32),
            view: 2,
            folder: String::new(),
        };
        remote.welcome = None;
        remote.say_covered(true);
        remote.welcome = Some(welcome(wire::COVERED_SINCE - 1));
        remote.say_covered(true);
        assert_eq!(remote.covered_said, None, "nothing kept as said");
        remote.welcome = Some(welcome(wire::COVERED_SINCE));
        remote.say_covered(true);
        remote.say_covered(true);
        assert_eq!(remote.covered_said, Some(true));
        let mut said = Vec::new();
        while let Some(msg) = server.try_recv() {
            if let ClientMsg::Covered(covered) = msg {
                said.push(covered);
            }
        }
        assert_eq!(said, [true], "once, and only to the server that knows it");
    }

    fn terminal_link() -> (tempfile::TempDir, wire::ServerConn, Space) {
        let dir = tempfile::tempdir().unwrap();
        let (mut server, client) = wire::Pipe::pair();
        let mut space = Space::Remote(Box::new(Remote::over(
            client,
            dir.path().to_owned(),
            wire::Display::default(),
            None,
        )));
        let Some(ClientMsg::Hello(hello)) = server.try_recv() else {
            panic!("no greeting")
        };
        // A regular terminal offers pasted data, never an unsolicited clipboard read.
        assert!(!hello.caps.clipboard_read);
        space.set_in_front(true);
        assert!(space.poll());
        assert!(matches!(server.try_recv(), Some(ClientMsg::Chrome(_))));
        assert!(!space.poll());
        (dir, server, space)
    }

    /// A row's answer goes to the server with what its row was drawn from; what came of it is
    /// given to the window that pressed, and another window's isn't; a link lost before it came
    /// is told of at once, even where nothing reconnects, never sends it again, and starts every
    /// button over (#172; codex-106 on 6aaa16f3, 6 and 7).
    #[test]
    #[cfg(unix)]
    fn a_rows_answer_says_what_came_of_it_and_a_lost_link_says_it_cant_be_confirmed() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        use wire::ListOutcome;
        let (_dir, mut server, mut space) = terminal_link();
        let drew = crate::above::Answering {
            allow: true,
            shown: 7,
            whole: true,
        };
        offer(&mut space, "ask:a\u{1f}1");
        space.answer_shown("ask:a\u{1f}1", 5, drew, 400);
        let Some(ClientMsg::Command(WireCommand::AnswerShown {
            press,
            key,
            occurrence,
            allow,
            shown,
            ms,
            whole,
        })) = server.try_recv()
        else {
            panic!("no answer sent")
        };
        assert_eq!(
            (key.as_str(), occurrence, allow, shown, ms, whole),
            ("ask:a\u{1f}1", 5, true, 7, 400, true)
        );
        let outcome = |press| ServerMsg::ListAnswered {
            press,
            outcome: ListOutcome::Changed,
        };
        server.send(&outcome(press + 50)).unwrap();
        server.send(&outcome(press)).unwrap();
        space.poll();
        space.poll();
        // For the window that pressed to show: never a word sent to the server's bar.
        assert_eq!(space.take_answer_notes(), [crate::above::CHANGED]);
        while let Some(msg) = server.try_recv() {
            assert!(
                !matches!(msg, ClientMsg::Command(WireCommand::Say(_))),
                "{msg:?}"
            );
        }
        // Pressed again, and the server stops for the second time: nothing reconnects, and the
        // press is told of at once, never sent again.
        offer(&mut space, "ask:a\u{1f}1");
        space.answer_shown("ask:a\u{1f}1", 5, drew, 400);
        let Space::Remote(remote) = &mut space else {
            unreachable!()
        };
        let link = remote.link;
        remote.restarted = true;
        drop(server);
        space.poll();
        assert_eq!(
            space.take_answer_notes(),
            [crate::above::ANSWER_UNCONFIRMED]
        );
        let Space::Remote(remote) = &space else {
            unreachable!()
        };
        assert!(matches!(remote.notice, Some(Notice::Stopped(_))));
        assert_eq!(remote.link, link + 1, "every button starts over");
        assert!(remote.pressed.is_empty(), "never sent again");
        // Every offer went with the link: the row offers nothing, and a press on a button
        // drawn before answers nothing and says so (codex-106 on e5e830bc, 2).
        assert_eq!(space.asked("ask:a\u{1f}1"), crate::inbox::Asked::default());
        assert_eq!(
            space.answer_shown("ask:a\u{1f}1", 5, drew, 400),
            Some(crate::above::CHANGED)
        );
        let Space::Remote(remote) = &space else {
            unreachable!()
        };
        assert!(remote.pressed.is_empty(), "nothing sent on a dead link");
    }

    /// What a server's last summary offered on a row, as a test's server would send it.
    fn offer(space: &mut Space, key: &str) {
        let Space::Remote(remote) = space else {
            unreachable!()
        };
        let asked = crate::inbox::Asked {
            words: vec!["Fake asks to run a command".into(), "make clean".into()],
            allow_once: true,
            reject_once: true,
        };
        remote.asked = vec![(key.to_string(), asked)];
    }

    /// A press on a link that hasn't come up yet goes nowhere and says so, and a press unheard
    /// of when the server says goodbye for good, which takes its workspace from the window
    /// before the next poll, is told of as the goodbye comes (codex-106 on e5e830bc, 2).
    #[test]
    fn a_press_after_a_lost_link_or_before_a_goodbye_is_told_of() {
        let (_dir, mut server, mut space) = terminal_link();
        let drew = crate::above::Answering {
            allow: false,
            shown: 7,
            whole: true,
        };
        offer(&mut space, "ask:a\u{1f}1");
        assert_eq!(space.answer_shown("ask:a\u{1f}1", 5, drew, 400), None);
        assert!(matches!(
            server.try_recv(),
            Some(ClientMsg::Command(WireCommand::AnswerShown { .. }))
        ));
        server
            .send(&ServerMsg::Bye {
                reason: wire::ByeReason::Stopped,
            })
            .unwrap();
        space.poll();
        assert_eq!(
            space.take_answer_notes(),
            [crate::above::ANSWER_UNCONFIRMED]
        );
        assert_eq!(space.asked("ask:a\u{1f}1"), crate::inbox::Asked::default());
        // Offered again on a link that's connecting: still nothing goes. Only Unix reconnects.
        #[cfg(unix)]
        {
            offer(&mut space, "ask:a\u{1f}1");
            let Space::Remote(remote) = &mut space else {
                unreachable!()
            };
            let (_send, receive) = std::sync::mpsc::channel();
            remote.connecting = Some(receive);
            assert_eq!(
                space.answer_shown("ask:a\u{1f}1", 5, drew, 400),
                Some(crate::above::CHANGED)
            );
            assert!(server.try_recv().is_none(), "nothing sent");
        }
    }

    /// A window with the row's Allow switched off sends no Allow, whatever its server, one of
    /// the same minor with it on, offered; its Deny goes with what the row was drawn from, as
    /// the server sent it, so the server takes it (claude-1; codex-106 on a2c1443f, 1).
    #[test]
    fn a_window_switched_off_sends_no_allow_and_its_deny_keeps_the_servers_words() {
        let (_dir, mut server, mut space) = terminal_link();
        offer(&mut space, "ask:a\u{1f}1");
        let asked = space.asked("ask:a\u{1f}1");
        assert!(
            asked.allow_once && !asked.words.is_empty(),
            "the server offers Allow"
        );
        let _off = crate::app::RowAllows::set(false);
        let drew = |allow| crate::above::Answering {
            allow,
            shown: asked.shown(),
            whole: true,
        };
        assert_eq!(
            space.answer_shown("ask:a\u{1f}1", 5, drew(true), 400),
            Some(crate::above::NOT_WHOLE)
        );
        assert!(server.try_recv().is_none(), "no Allow sent");
        assert_eq!(
            space.answer_shown("ask:a\u{1f}1", 5, drew(false), 400),
            None
        );
        let Some(ClientMsg::Command(WireCommand::AnswerShown { allow, shown, .. })) =
            server.try_recv()
        else {
            panic!("Deny sent")
        };
        assert!(!allow);
        assert_eq!(shown, asked.shown(), "what the server sent, words and all");
    }

    /// A snapshot holding something this window can't read is asked for again, and the
    /// window stays on the state route if the repair reads; only a second unreadable one in
    /// a row sends it back to frames (Codex's batch 1 review, 9).
    #[test]
    fn one_unreadable_snapshot_is_repaired_and_two_fall_back_to_frames() {
        use wire::state::{Object, Snapshot, Start};
        OFFER_STATE.with(|offer| offer.set(true));
        let (_dir, mut server, mut space) = terminal_link();
        OFFER_STATE.with(|offer| offer.set(false));
        let snapshot = |seq, objects| {
            ServerMsg::Snapshot(Snapshot {
                epoch: 1,
                seq,
                objects,
                through: 0,
            })
        };
        let unknown = || vec![Object::Unknown(rmpv::Value::from("Fold"))];
        let shell = || vec![Object::Shell(Box::default())];
        let said = |server: &mut wire::ServerConn| {
            std::iter::from_fn(|| server.try_recv()).collect::<Vec<_>>()
        };
        let on_state = |space: &Space| match space {
            Space::Remote(remote) => remote.state.borrow().is_some() && !remote.frames_only,
            Space::Local(_) => false,
        };
        server
            .send(&ServerMsg::StateStart(Start {
                version: wire::state::VERSION,
                epoch: 1,
                kinds: vec!["Shell".into()],
                minor: 0,
            }))
            .unwrap();
        server.send(&snapshot(1, unknown())).unwrap();
        space.poll();
        let back = said(&mut server);
        assert!(
            back.iter().any(|m| matches!(m, ClientMsg::Resync(_))),
            "{back:?}"
        );
        assert!(on_state(&space), "one unreadable snapshot is repaired");

        server.send(&snapshot(2, shell())).unwrap();
        space.poll();
        let back = said(&mut server);
        assert!(
            back.iter()
                .any(|m| matches!(m, ClientMsg::Applied { seq: 2 })),
            "{back:?}"
        );
        assert!(on_state(&space));

        server.send(&snapshot(3, unknown())).unwrap();
        server.send(&snapshot(4, unknown())).unwrap();
        space.poll();
        assert!(!on_state(&space), "two in a row go back to frames");
    }

    #[test]
    fn a_terminal_applies_and_saves_notification_changes_on_its_own_machine() {
        let home = tempfile::tempdir().unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
        let (dir, mut server, mut window) = terminal_link();
        assert!(window.notifies());
        server
            .send(&ServerMsg::Display(wire::DisplayChange {
                notify: Some(false),
                ..Default::default()
            }))
            .unwrap();
        window.poll();
        assert!(!window.notifies());
        let stored = crate::settings::Settings::load_with(
            Some(&home.path().join(".config/cellix/settings.json")),
            dir.path(),
        );
        assert_eq!(stored.notify, Some(false));
        assert!(!dir.path().join(".cellix/settings.json").exists());
        let ClientMsg::Hello(again) = hello(wire::Display::default(), None, &stored, 0) else {
            unreachable!()
        };
        assert_eq!(again.display.notify, Some(false));
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = None);
    }

    #[test]
    fn terminal_shortcuts_are_actions_only_in_the_editor_and_save_on_the_client() {
        let home = tempfile::tempdir().unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
        let (dir, mut server, mut window) = terminal_link();
        let name = "Preferences: Open Settings";
        let keys = wire::Keyboard {
            keybindings: [(name.to_owned(), vec!["Ctrl+K".into()])].into(),
            ..Default::default()
        };
        server
            .send(&ServerMsg::Display(wire::DisplayChange {
                keyboard: Some(keys.clone()),
                ..Default::default()
            }))
            .unwrap();
        for shortcut_actions in [true, false] {
            server
                .send(&ServerMsg::View(wire::ViewFacts {
                    shortcut_actions,
                    ..Default::default()
                }))
                .unwrap();
            window.poll();
            let key = KeyEvent::ctrl('k');
            assert_eq!(window.command_for(key), Some(Command::OpenSettings));
            window.handle(Event::Key(key));
            let message = server.try_recv().unwrap();
            if shortcut_actions {
                assert_eq!(
                    message,
                    ClientMsg::Command(wire::WireCommand::Shortcut(name.into()))
                );
            } else {
                assert!(matches!(
                    message,
                    ClientMsg::Input(wire::Input::Key {
                        key: wire::Key::Char('k'),
                        ..
                    })
                ));
            }
        }
        let stored = crate::settings::Settings::load_with(
            Some(&home.path().join(".config/cellix/settings.json")),
            dir.path(),
        );
        assert_eq!(stored.keybindings, keys.keybindings);
        assert!(!dir.path().join(".cellix/settings.json").exists());
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = None);
    }

    #[test]
    fn a_terminal_wheel_burst_reaches_the_server_whole_before_the_next_press() {
        for minor in [3, 4] {
            let (dir, mut server, mut window) = terminal_link();
            server
                .send(&ServerMsg::Welcome(wire::Welcome {
                    major: wire::MAJOR,
                    minor,
                    version: env!("CARGO_PKG_VERSION").into(),
                    runtime: "a".repeat(32),
                    view: 1,
                    folder: dir.path().display().to_string(),
                }))
                .unwrap();
            window.poll();
            let mouse = |kind, x| {
                Event::Mouse(MouseEvent {
                    kind,
                    x,
                    y: 10,
                    fine_x: f32::from(x) + 0.25,
                    fine_y: 10.5,
                    mods: Default::default(),
                })
            };
            let down = mouse(MouseKind::ScrollDown, 31);
            let mut input = vec![down; 10];
            input.push(mouse(MouseKind::Left, 31));
            input.extend(vec![mouse(MouseKind::ScrollUp, 31); 2]);
            input.extend(vec![mouse(MouseKind::ScrollUp, 32); 3]);
            for event in &input {
                window.handle(event.clone());
            }
            window.poll();
            let mut batches = Vec::new();
            while let Some(message) = server.try_recv() {
                if let ClientMsg::Input(input) = message {
                    batches.push(crate::server::input::events(input, (100, 30)));
                }
            }
            let counts: Vec<_> = batches.iter().map(Vec::len).collect();
            assert_eq!(batches.into_iter().flatten().collect::<Vec<_>>(), input);
            if minor == 3 {
                assert_eq!(counts, vec![1; input.len()]);
            } else {
                assert_eq!(counts, [10, 1, 2, 3]);
            }
        }
    }

    #[test]
    fn the_terminal_waits_for_a_real_frame_at_its_size() {
        let (_dir, mut server, window) = terminal_link();
        let Space::Remote(mut window) = window else {
            unreachable!()
        };
        assert!(
            !window.frame_fits(),
            "the initial blank grid is only storage"
        );
        let (cols, rows) = window.size();
        let mut next = Grid::new(cols, rows, window.theme.activity);
        next.label(0, 0, "Connected", window.theme.status, cols);
        let mut sent = wire::ledger::Sent::new(window.display.link);
        let (frame, _) = wire::grid::Sender::new()
            .frame(&next, None, &mut sent)
            .unwrap();
        server.send(&ServerMsg::Frame(frame)).unwrap();
        assert!(window.poll());
        assert!(window.frame_fits());
        assert_eq!(window.grid, next);
        window.handle(Event::Resize(cols + 1, rows));
        assert!(!window.frame_fits());
    }

    #[test]
    fn terminal_effects_reach_the_window_without_a_new_frame() {
        let (_dir, mut server, mut window) = terminal_link();
        server
            .send(&ServerMsg::Pointer(wire::Pointer::Grab))
            .unwrap();
        assert!(window.poll(), "a change of pointer must reach the terminal");
        assert_eq!(window.pointer(), "grab");
        server
            .send(&ServerMsg::Clipboard("copied text".into()))
            .unwrap();
        assert!(window.poll(), "a copy needs a flush even on a still screen");
        assert_eq!(window.take_clipboard().as_deref(), Some("copied text"));
        assert_eq!(window.take_clipboard(), None);
        let facts = wire::ViewFacts {
            transfer: true,
            ..Default::default()
        };
        server.send(&ServerMsg::View(facts)).unwrap();
        assert!(window.poll());
        assert!(window.transfer_waiting());
        let packet = "\x1b]5113;id=1;file\x1b\\";
        server.send(&ServerMsg::Transfer(packet.into())).unwrap();
        assert!(window.poll(), "flush each transfer packet");
        assert_eq!(window.take_terminal(), [packet]);
        assert!(window.take_terminal().is_empty());
        window.transfer_message("id=1;ok");
        assert!(
            matches!(server.try_recv(), Some(ClientMsg::Transfer(reply)) if reply == "id=1;ok")
        );
        server
            .send(&ServerMsg::View(wire::ViewFacts::default()))
            .unwrap();
        assert!(window.poll());
        assert!(!window.transfer_waiting(), "end the wait with the transfer");
        server
            .send(&ServerMsg::Notify {
                title: "folder".into(),
                body: "May I edit the project?".into(),
                kind: wire::NotifyKind::NeedsYou,
            })
            .unwrap();
        window.poll();
        assert_eq!(
            window.take_fresh(),
            [("May I edit the project?".into(), true)]
        );
        assert!(window.take_fresh().is_empty());
    }

    #[test]
    fn terminal_focus_colour_and_workspace_chrome_change_once_per_event() {
        let (_dir, mut server, mut window) = terminal_link();
        window.set_window_focused(false);
        window.window_left();
        window.set_window_focused(true);
        window.window_returned();
        window.follow_look(true, (244, 244, 240));
        window.set_above(Some(Tab::Notifications));
        window.set_workspaces(3);
        window.set_status_room((17, 8));
        window.poll();
        window.poll();
        for expected in [false, true] {
            assert!(
                matches!(server.try_recv(), Some(ClientMsg::Focus(value)) if value == expected)
            );
        }
        assert!(matches!(
            server.try_recv(),
            Some(ClientMsg::Look {
                light: true,
                background: cellix_render::Rgb(244, 244, 240)
            })
        ));
        let Some(ClientMsg::Chrome(chrome)) = server.try_recv() else {
            panic!("missing chrome")
        };
        assert_eq!(chrome.workspaces, 3);
        assert!(chrome.front);
        assert_eq!(chrome.above, Some(wire::AboveTab::Notifications));
        assert_eq!(chrome.bar, wire::BarPlace::SharedRow { left: 17, right: 8 });
        assert!(server.try_recv().is_none());
        // A bar with a row of its own under the status bar says so, so the server's foot is
        // two rows and its chips the two-row foot's height (b13's foot fix).
        window.set_status_room((0, 0));
        window.set_bar_row(true);
        window.poll();
        let Some(ClientMsg::Chrome(chrome)) = server.try_recv() else {
            panic!("missing chrome for the bar's own row")
        };
        assert_eq!(chrome.bar, wire::BarPlace::OwnRow);
    }

    #[test]
    fn aging_a_notification_does_not_send_an_idle_window_back_to_the_server() {
        let (dir, mut server, mut window) = terminal_link();
        let item = Waiting {
            occurrence: 0,
            kind: crate::inbox::Kind::TestFailed,
            key: "test".into(),
            title: "Test failed".into(),
            detail: "a check".into(),
            target: crate::inbox::Target::Tests,
            since: Instant::now() - Duration::from_secs(2),
        };
        let row = Listed {
            item,
            place: "app".into(),
            root: dir.path().to_owned(),
            here: true,
            answerable: false,
            asked: Default::default(),
        };
        window.set_inbox_shared(Some(vec![row.clone()]));
        window.poll();
        let Some(ClientMsg::Chrome(first)) = server.try_recv() else {
            panic!("no inbox")
        };
        assert!(first.inbox_shared[0].ago_ms >= 2000);
        std::thread::sleep(Duration::from_millis(5));
        window.set_inbox_shared(Some(vec![row]));
        window.poll();
        assert!(server.try_recv().is_none());
        window.set_inbox_shared(None);
        window.poll();
        assert!(
            matches!(server.try_recv(), Some(ClientMsg::Chrome(c)) if c.inbox_shared.is_empty())
        );
    }

    /// A question in the window's shared inbox reaches each folder's server in a kind that
    /// server reads: a request for leave below 1.21, which knows no question and would drop
    /// it as unknown, and a question from 1.21. Before the server's Welcome says which, it's
    /// sent as the request for leave every server knows, then again as a question once a
    /// server new enough says so (Codex's batch 6 review, 3).
    #[test]
    fn a_shared_question_reaches_each_server_in_a_kind_it_reads() {
        for minor in [16, 20, 21, wire::MINOR] {
            let (dir, mut server, mut window) = terminal_link();
            let row = Listed {
                item: Waiting {
                    occurrence: 0,
                    kind: crate::inbox::Kind::Question,
                    key: "ask".into(),
                    title: "Codex asks: which table first?".into(),
                    detail: String::new(),
                    target: crate::inbox::Target::Tests,
                    since: Instant::now(),
                },
                place: "app".into(),
                root: dir.path().to_owned(),
                here: false,
                answerable: false,
                asked: Default::default(),
            };
            window.set_inbox_shared(Some(vec![row]));
            window.poll();
            let Some(ClientMsg::Chrome(early)) = server.try_recv() else {
                panic!("no inbox before the Welcome")
            };
            assert_eq!(
                early.inbox_shared[0].kind,
                wire::InboxKind::Permission,
                "before the Welcome, as every server reads it"
            );
            server
                .send(&ServerMsg::Welcome(wire::Welcome {
                    major: wire::MAJOR,
                    minor,
                    version: env!("CARGO_PKG_VERSION").into(),
                    runtime: "a".repeat(32),
                    view: 1,
                    folder: dir.path().display().to_string(),
                }))
                .unwrap();
            window.poll();
            window.poll();
            let kinds: Vec<_> = std::iter::from_fn(|| server.try_recv())
                .filter_map(|msg| match msg {
                    ClientMsg::Chrome(chrome) => Some(chrome.inbox_shared[0].kind),
                    _ => None,
                })
                .collect();
            if minor < 21 {
                assert!(
                    kinds.is_empty(),
                    "at 1.{minor} it was right already: {kinds:?}"
                );
            } else {
                assert_eq!(kinds, [wire::InboxKind::Question], "at 1.{minor}");
            }
        }
    }

    /// Ctrl+2 reaches a server from 1.28, which reads it as a numbered tab's key; a server
    /// before that could not decode it, so it is sent nothing (and an older one, 1.27, meets none).
    #[test]
    fn a_numbered_tabs_key_is_sent_only_to_a_server_that_reads_it() {
        for minor in [27, 28] {
            let (dir, mut server, mut window) = terminal_link();
            server
                .send(&ServerMsg::Welcome(wire::Welcome {
                    major: wire::MAJOR,
                    minor,
                    version: env!("CARGO_PKG_VERSION").into(),
                    runtime: "a".repeat(32),
                    view: 1,
                    folder: dir.path().display().to_string(),
                }))
                .unwrap();
            window.poll();
            while server.try_recv().is_some() {}
            window.handle(Event::Key(KeyEvent {
                key: Key::Number(2),
                mods: cellix_input::Mods {
                    ctrl: true,
                    ..Default::default()
                },
            }));
            let sent: Vec<_> = std::iter::from_fn(|| server.try_recv()).collect();
            let key = sent.iter().any(|m| {
                matches!(
                    m,
                    ClientMsg::Input(wire::Input::Key {
                        key: wire::Key::Number(2),
                        ..
                    })
                ) || matches!(m, ClientMsg::Command(wire::WireCommand::Shortcut(_)))
            });
            assert_eq!(
                key,
                minor >= wire::NUMBER_KEYS_SINCE,
                "at 1.{minor}: {sent:?}"
            );
        }
    }

    #[test]
    fn clipboard_reads_require_a_recent_press_in_the_active_view_and_only_return_a_picture() {
        let (_dir, mut server, mut window) = terminal_link();
        window.set_terminal_clipboard(true);
        let ask = |server: &mut wire::ServerConn, window: &mut Space, id| {
            server.send(&ServerMsg::ReadClipboard { id }).unwrap();
            window.poll();
        };
        let refused = |server: &mut wire::ServerConn, id| {
            assert!(
                matches!(server.try_recv(), Some(ClientMsg::ClipboardAnswer {id: reply, picture: None}) if reply == id)
            );
        };
        ask(&mut server, &mut window, 1);
        refused(&mut server, 1);
        let press = |server: &mut wire::ServerConn, window: &mut Space| {
            window.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Left,
                x: 5,
                y: 1,
                fine_x: 5.0,
                fine_y: 1.5,
                mods: Default::default(),
            }));
            assert!(matches!(server.try_recv(), Some(ClientMsg::Input(_))));
        };
        press(&mut server, &mut window);
        if let Space::Remote(r) = &mut window {
            r.last_press = Some(Instant::now() - READ_WAIT - Duration::from_secs(1));
        }
        ask(&mut server, &mut window, 2);
        refused(&mut server, 2);
        press(&mut server, &mut window);
        ask(&mut server, &mut window, 3);
        assert_eq!(
            window.take_terminal(),
            [cellix_term::clipboard::read_request(".", None)]
        );
        assert_eq!(window.clipboard_answered(&["text/plain".into()]), None);
        refused(&mut server, 3);
        press(&mut server, &mut window);
        ask(&mut server, &mut window, 4);
        assert!(window.asking_clipboard());
        assert_eq!(
            window.clipboard_answered(&["image/png".into()]),
            Some(cellix_term::clipboard::read_request("image/png", None))
        );
        window.paste_picture(b"png", "image/png");
        assert!(
            matches!(server.try_recv(), Some(ClientMsg::ClipboardAnswer {id: 4, picture: Some(picture)}) if picture.bytes == b"png" && picture.mime == "image/png")
        );
        assert!(!window.asking_clipboard());
        press(&mut server, &mut window);
        window.set_in_front(false);
        ask(&mut server, &mut window, 5);
        assert!(matches!(server.try_recv(), Some(ClientMsg::Chrome(_))));
        refused(&mut server, 5);
    }

    /// With a button down the server is told its display again, the same, once, though a size
    /// that didn't change is otherwise left unsaid. A server before 0.41.3 makes nothing of it.
    #[test]
    fn a_window_that_lets_go_of_a_drag_says_its_display_again() {
        for (version, lets_go) in [
            ("0.36.0", false),
            ("0.41.1", false),
            ("0.41.2", false),
            ("0.41.3", true),
            ("0.42.0-beta.1", true),
            ("1.0.0", true),
            ("odd", false),
        ] {
            assert_eq!(lets_go_of_drags(version), lets_go, "{version}");
        }
        let dir = tempfile::tempdir().unwrap();
        let (mut server, client) = wire::Pipe::pair();
        let display = wire::Display::default();
        let mut remote = Remote::over(client, dir.path().to_owned(), display.clone(), None);
        let welcome = ServerMsg::Welcome(wire::Welcome {
            major: wire::MAJOR,
            minor: wire::MINOR,
            version: env!("CARGO_PKG_VERSION").into(),
            runtime: "a".repeat(32),
            view: 1,
            folder: dir.path().display().to_string(),
        });
        server.send(&welcome).unwrap();
        remote.poll();
        let told = |server: &mut wire::ServerConn| {
            let mut told = 0;
            while let Some(msg) = server.try_recv() {
                if let ClientMsg::Resize(said) = msg {
                    assert_eq!(said, display);
                    told += 1;
                }
            }
            told
        };
        told(&mut server);
        remote.let_go_of_drags();
        assert_eq!(told(&mut server), 0, "nothing is held down");
        let mouse = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                x: 5,
                y: 5,
                fine_x: 5.0,
                fine_y: 5.0,
                mods: Default::default(),
            })
        };
        remote.handle(mouse(MouseKind::Left));
        remote.handle(mouse(MouseKind::Drag));
        remote.let_go_of_drags();
        remote.let_go_of_drags();
        assert_eq!(told(&mut server), 1);
        remote.handle(mouse(MouseKind::Up));
        remote.let_go_of_drags();
        assert_eq!(told(&mut server), 0);
    }

    #[test]
    fn a_notice_replaces_a_short_frames_status_and_only_its_visible_words_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = wire::Pipe::pair();
        let mut remote = Remote::over(
            client,
            dir.path().to_owned(),
            wire::Display {
                cols: 120,
                rows: 32,
                ..Default::default()
            },
            None,
        );
        remote.chrome.room.set((20, 10));
        remote.grid = Grid::new(120, 31, remote.theme.activity);
        remote.grid.label(
            2,
            30,
            "Restarted the workspace server    Quit",
            remote.theme.status,
            120,
        );
        let mut shown = Grid::new(120, 32, remote.theme.activity);
        for (notice, words) in [
            (Notice::Stopped("It stopped again".into()), "Server stopped"),
            (
                Notice::Version {
                    version: "0.39.0".into(),
                    older: true,
                },
                "Restart required",
            ),
        ] {
            remote.notice = Some(notice);
            remote.draw(&mut shown);
            assert!(!shown.text().contains("Restarted"));
            assert_eq!(shown.text().matches("Quit").count(), 1);
            let foot = shown.row_text(31);
            assert!(foot.contains(words), "{foot}");
            if words == "Restart required" {
                assert!(shown.text().contains("Workspace Cellix 0.39.0"));
                assert!(
                    shown
                        .text()
                        .contains(concat!("Window Cellix ", env!("CARGO_PKG_VERSION")))
                );
                assert!(!shown.text().contains("Show Log"));
            }
            let (y, start, end) = remote.notice_actions.get().status.unwrap();
            assert_eq!((y, start), (31, 20.0));
            for x in [start - 0.1, end + 0.1] {
                remote.handle(Event::Mouse(MouseEvent {
                    x: x as u16,
                    y,
                    fine_x: x,
                    fine_y: f32::from(y) + 0.5,
                    kind: MouseKind::Left,
                    mods: Default::default(),
                }));
                assert!(!matches!(remote.notice, Some(Notice::Connecting)));
            }
        }
        remote.handle(Event::Resize(27, 16));
        assert!(remote.notice_actions.get().status.is_none());
        let mut narrow = Grid::new(27, 16, remote.theme.activity);
        remote.draw(&mut narrow);
        assert!(remote.notice_actions.get().status.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_stopped_workspace_reads_its_log_on_request_and_never_through_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let (_server, client) = wire::Pipe::pair();
        let mut remote = Remote::over(
            client,
            dir.path().to_owned(),
            wire::Display {
                cols: 120,
                rows: 32,
                ..Default::default()
            },
            None,
        );
        remote.notice = Some(Notice::Stopped("It stopped again".into()));
        let folder = crate::hold::folder_of(&remote.root);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("server.log");
        let mut shown = Grid::new(120, 32, remote.theme.activity);
        let press = |remote: &mut Remote| {
            let b = remote.notice_actions.get().log.expect("log button");
            let (x, y) = b.at;
            remote.handle(Event::Mouse(MouseEvent {
                x,
                y,
                fine_x: f32::from(x) + 0.5,
                fine_y: f32::from(y) + 0.5 - b.raise,
                kind: MouseKind::Left,
                mods: Default::default(),
            }));
        };
        remote.draw(&mut shown);
        assert!(shown.text().contains("Show Log"));
        std::fs::write(
            &path,
            format!(
                "{}\nfirst\nsecond\nthird\nfourth\nfifth\nlast entry\n",
                "a".repeat(9000)
            ),
        )
        .unwrap();
        press(&mut remote);
        remote.draw(&mut shown);
        assert!(shown.text().contains("last entry"), "{}", shown.text());
        assert!(!shown.text().contains("first"));
        assert!(shown.text().contains("Hide Log"));
        assert!(shown.text().contains("Restart Workspace"));
        press(&mut remote);
        remote.draw(&mut shown);
        assert!(!shown.text().contains("last entry"));
        let private = dir.path().join("unrelated");
        std::fs::rename(&path, &private).unwrap();
        std::os::unix::fs::symlink(private, path).unwrap();
        press(&mut remote);
        remote.draw(&mut shown);
        assert!(shown.text().contains("No server log"));
        assert!(!shown.text().contains("last entry"));
        remote.handle(Event::Key(KeyEvent::plain(Key::Esc)));
        remote.draw(&mut shown);
        assert!(shown.text().contains("Show Log"));
    }

    #[test]
    fn a_compatible_server_version_is_reported_once_and_reconnecting_drops_typing() {
        let dir = tempfile::tempdir().unwrap();
        let (mut server, client) = wire::Pipe::pair();
        let mut remote = Remote::over(
            client,
            dir.path().to_owned(),
            wire::Display::default(),
            None,
        );
        assert!(matches!(server.try_recv(), Some(ClientMsg::Hello(_))));
        let welcome = ServerMsg::Welcome(wire::Welcome {
            major: wire::MAJOR,
            minor: wire::MINOR,
            version: "0.36.0".into(),
            runtime: "a".repeat(32),
            view: 1,
            folder: dir.path().display().to_string(),
        });
        server.send(&welcome).unwrap();
        remote.poll();
        assert!(remote.notice.is_none());
        remote.handle(Event::Paste("before".into()));
        remote.notice = Some(Notice::Connecting);
        remote.handle(Event::Paste("during".into()));
        remote.handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
        remote.notice = None;
        remote.handle(Event::Paste("after".into()));
        remote.poll();
        let mut said = Vec::new();
        let mut pastes = Vec::new();
        while let Some(message) = server.try_recv() {
            match message {
                ClientMsg::Command(WireCommand::Say(words)) => said.push(words),
                ClientMsg::Paste(wire::Paste::Text(text)) => pastes.push(text),
                ClientMsg::Chrome(_) => {}
                other => panic!("unexpected message {other:?}"),
            }
        }
        assert_eq!(said.len(), 1);
        assert!(said[0].contains("0.36.0"));
        assert_eq!(pastes, ["before", "after"]);

        remote.handle(Event::Resize(120, 32));
        remote.grid = Grid::new(120, 32, remote.theme.activity);
        remote
            .grid
            .label(2, 31, "Restarted", remote.theme.status, 120);
        remote.notice = Some(Notice::Stopped("It stopped again".to_string()));
        let mut shown = remote.grid.clone();
        remote.draw(&mut shown);
        assert!(shown.row_text(31).contains("Server stopped"));
        assert!(!shown.text().contains("Restarted"));
        // What stopped is a failure, in the failure's red; a server to restart for a newer
        // Cellix waits on the person, in the amber (#154).
        let colour_of = |grid: &Grid, words: &str| {
            let row = grid.row_text(31);
            let at = row
                .find(words)
                .unwrap_or_else(|| panic!("{words} in {row}"));
            grid.cell(row[..at].chars().count() as u16, 31).style.fg
        };
        assert_eq!(
            colour_of(&shown, "Server stopped"),
            Want::Failed.colour(&remote.theme)
        );
        remote.notice = Some(Notice::Version {
            version: "0.40.0".to_string(),
            older: false,
        });
        let mut shown = remote.grid.clone();
        remote.draw(&mut shown);
        assert_eq!(
            colour_of(&shown, "Restart required"),
            Want::Approval.colour(&remote.theme)
        );
        remote.notice = Some(Notice::Stopped("It stopped again".to_string()));
        remote.run(Command::Quit);
        assert!(remote.quit);
    }

    #[test]
    fn the_window_reads_the_servers_status_items_and_sends_one_close_for_its_tile() {
        let dir = tempfile::tempdir().unwrap();
        let (mut server, client) = wire::Pipe::pair();
        let remote = Remote::over(
            client,
            dir.path().to_owned(),
            wire::Display::default(),
            None,
        );
        let mut space = Space::Remote(Box::new(remote));
        assert!(matches!(server.try_recv(), Some(ClientMsg::Hello(_))));
        server
            .send(&ServerMsg::View(wire::ViewFacts {
                status_paint: (12, 21),
                status_items: wire::StatusItems {
                    workspaces: Some((2, 8)),
                    bell: Some((10, 12)),
                    tail: Some(26),
                    ..Default::default()
                },
                transfer: true,
                ..Default::default()
            }))
            .unwrap();
        assert!(space.poll());
        assert_eq!(space.status_paint(), (12, 21));
        assert_eq!(space.status_workspaces(), Some((2, 8)));
        assert_eq!(space.status_bell(), Some((10, 12)));
        assert_eq!(space.status_tail(), Some(26));
        assert!(space.transfer_waiting());
        // Stopped, the bar says so in place of its items, which take no room: the machine's
        // name stood 341 px from the edge where they had been (321-server-stopped). Quit
        // alone stays, which works with no server, and the name ends before it (#158).
        if let Space::Remote(remote) = &mut space {
            remote.notice = Some(Notice::Stopped("It stopped again".to_string()));
        }
        let quit = crate::app::quit_cell(space.size()).expect("room for Quit");
        assert_eq!(
            (
                space.status_workspaces(),
                space.status_bell(),
                space.status_tail()
            ),
            (None, None, Some(quit.x - crate::app::QUIT_LEAD))
        );
        assert_eq!(
            (space.status_compass(), space.status_full_room()),
            (None, 0)
        );
        if let Space::Remote(remote) = &mut space {
            remote.notice = None;
        }
        space.run(Command::OpenSettings);
        space.set_closing_workspace(true);
        space.run(Command::Quit);
        let commands = std::iter::from_fn(|| server.try_recv())
            .filter_map(|m| match m {
                ClientMsg::Command(command) => Some(command),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            commands,
            [
                WireCommand::Run("Preferences: Open Settings".into()),
                WireCommand::CloseWorkspace
            ]
        );
    }
}
