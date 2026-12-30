//! A Cellix workspace drawn by Desktop itself (#79): the grid its server sends as frames,
//! applied and drawn with `grid_paint`, with no terminal emulator between. The connection's
//! states (connecting, reattaching, retrying, Retry, Reopen Folder) stay `recovery.rs`'s, as
//! they are for the terminal widget; this owns the link of the current generation, the grid
//! it built, and what the server last said of the workspace.
//!
//! While a link is down the last frame stays, marked stale and taking no input; the first
//! frame of the next link is a whole one, from a blank grid.

mod input;
pub(crate) mod offer;
mod state_route;
pub use input::Asked;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use cellix_render::Grid;
use cellix_wire::{
    ByeReason, Caps, ClientKind, ClientMsg, Display, DisplayChange, Hello, Link as Reach, Pointer,
    Refused, ServerMsg, StreamOptions, Summary, Tier, Welcome, grid, ledger,
};
use egui::{Context, Pos2, Rect, Ui, pos2, vec2};

use crate::grid_paint::{CellPixels, GridPaint};
use crate::wire_link::Link;

/// Each half of the caret's blink, as Cellix's own (`app/blink.rs`).
const BLINK: Duration = Duration::from_millis(500);
/// Points kept clear round the grid, as the terminal widget keeps a client's.
const GAP: f32 = 8.;
/// Points under the pane's foot the grid's last row doesn't reach.
const FOOT: f32 = 4.;

/// What the server said, for the terminal widget that holds this view to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Welcomed(Welcome),
    Refused(Refused),
    /// The link ended, with the child's exit status and the last of what it said on stderr.
    Ended {
        status: i32,
        stderr: String,
    },
    Bye(ByeReason),
    Clipboard(String),
    ReadClipboard(u32),
    CommentPicture(u64),
    Notify {
        title: String,
        body: String,
    },
    Said(String),
    /// The state route spoke what this view can't read, twice: the holder connects again,
    /// for frames.
    FramesOnly,
}

use cellix_desktop::Appearance as Settings;

/// Where the grid stands in the pane and how big its cells are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The grid's top left, in points, on a whole device pixel.
    pub origin: Pos2,
    pub cell: CellPixels,
    pub cols: u16,
    pub rows: u16,
    /// Device pixels under the last row that the foot stands in.
    pub under: usize,
    pub scale: f32,
}

/// The height of a row, near `nominal` pixels and no shorter than `least`, that leaves the
/// least of `tall` pixels over under the last row: as Cellix's terminal client fits its rows
/// (`fitted_in` in `terminal.rs`), so a pane rarely ends with most of a row empty.
fn fitted(nominal: usize, least: usize, tall: usize) -> usize {
    let reach = ((nominal as f32 * 0.05).round() as usize).max(1);
    let from = nominal.saturating_sub(reach).max(least.max(1));
    (from..=nominal + reach)
        .min_by_key(|row| (tall % row, row.abs_diff(nominal)))
        .unwrap_or(nominal)
}

/// Lays a grid out in `outer` (points) at `scale` device pixels a point, with cells of
/// `base` points before the workspace's own Interface size and Row height.
fn lay_out(outer: Rect, scale: f32, base: egui::Vec2, settings: &Settings) -> Layout {
    let size = settings.font.scale(settings.interface_size);
    let pixels = |points: f32| ((points * scale * size).round() as usize).max(2);
    let (col, line) = (pixels(base.x), pixels(base.y));
    // Rows may reach down to FOOT over the pane's foot; columns stand GAP off each side.
    let left = (outer.min.x + GAP) * scale;
    let top = ((outer.min.y + GAP) * scale).ceil();
    let wide = ((outer.max.x - GAP) * scale - left).max(0.) as usize;
    let tall = ((outer.max.y - GAP) * scale - top).max(0.) as usize;
    let reach = ((outer.max.y - FOOT) * scale - top).max(0.) as usize;
    let times = settings.rows_tall;
    let row = if (1.05..=2.0).contains(&times) {
        fitted((line as f32 * times).round() as usize, line + 1, tall)
    } else {
        line
    };
    let cols = (wide / col).clamp(2, 1000) as u16;
    let rows = (tall / row).clamp(1, 500) as u16;
    let under = reach.saturating_sub(rows as usize * row).min(2 * line - 1);
    // What whole columns leave over, shared either side, on a whole pixel.
    let side = (wide.saturating_sub(cols as usize * col) / 2) as f32;
    let origin = pos2((left.round() + side) / scale, top / scale);
    Layout {
        origin,
        cell: CellPixels::new(col, row, line),
        cols,
        rows,
        under,
        scale,
    }
}

/// Desktop's own modal, question or page is over its windows' views this frame (`draw` says).
pub(crate) fn desktop_covers(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("desktop-covers")))
        .unwrap_or(false)
}

pub(crate) fn set_desktop_covers(ctx: &Context, over: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("desktop-covers"), over));
}

pub struct CellixView {
    link: Option<Link>,
    /// This window, the same through its reconnects, so the server never counts it twice
    /// among a workspace's windows (#108).
    window: u64,
    /// The grid as the server last sent it, and the frame it's at.
    mirror: grid::Mirror,
    /// The last frame taken in by a view on the screen and not painted yet: acknowledged once
    /// `show` paints it, so the server counts what this window shows, not what it has taken in
    /// (Codex's batch 8 review, 3).
    unacked: Option<u64>,
    /// `show` painted this view since the last poll: it's on the screen. Every tab is polled
    /// each update, so one not painted since is behind, or its window minimised; it takes no
    /// keys, and acknowledges frames as they come, so it's current the moment it's shown.
    painted: bool,
    /// The last frame painted, acknowledged as the next update starts: after the input of
    /// the update it was painted in, which was decided under the picture before it (Codex's
    /// final recheck, 3).
    shown_ack: Option<u64>,
    /// The dialog placement the last frame taken in draws (`Frame::dialog`).
    frame_dialog: Option<u64>,
    /// The dialog placement painted where the person sees it, and since when: from its first
    /// paint, none while the view is behind or its window minimised, and again from the paint
    /// after a resize. Each input says how long, by this clock (`ClientMsg::Seen`; Codex's
    /// recheck of 0163907a).
    seen_dialog: Option<(u64, Instant)>,
    /// Painted at some time: a view that never was is a test's, or not yet shown.
    ever_painted: bool,
    /// Something of Desktop's own is over this view's next paint (the holder says: the find
    /// bar, a drag's ghost). `show` takes it.
    desktop_over: bool,
    /// The last paint proved the person could see the grid: nothing over it, enabled, a whole
    /// rect, the grid at the layout's size and inside what's clipped, not dimmed (#185).
    seen_paint: bool,
    /// What `ClientMsg::Covered` last said to this link; none yet.
    sent_covered: Option<bool>,
    /// This update is the first it's painted in since it was behind: with a dialog up, its
    /// input, sent before anyone saw it, is dropped.
    came_back: bool,
    held: ledger::Held,
    paint: GridPaint,
    motion: bool,
    pub open_settings: bool,
    layout: Option<Layout>,
    last_area: Option<(Rect, f32, egui::Vec2)>,
    /// The display last sent.
    sent: Option<Display>,
    keyboard: cellix_wire::Keyboard,
    bindings: cellix_components::keys::Bindings,
    shortcut_actions: bool,
    recording_shortcut: bool,
    keyboard_changed: bool,
    import_vscode: bool,
    settings: Settings,
    welcome: Option<Welcome>,
    summary: Option<Summary>,
    title: Option<String>,
    pointer: Pointer,
    /// The link went: what's shown is the last frame, and takes no input.
    stale: bool,
    light: bool,
    focused: bool,
    held_button: bool,
    last_pointer: Option<(f32, f32)>,
    /// The modifiers the server last heard with the pointer: Ctrl or Command pressed or let go
    /// over a link changes its look before the pointer moves, as it does in VS Code.
    pointer_mods: cellix_wire::Mods,
    wheel: (f32, f32),
    blink_since: Instant,
    heard: Vec<Heard>,
    wake: Arc<OnceLock<Context>>,
    /// Desktop's theme setting, said in each Hello.
    theme: Option<String>,
    remote: bool,
    /// The window drawn from the workspace's data, once a server starts the state route.
    route: state_route::Route,
    /// The file the server offered, being copied here to open (#106).
    pulls: crate::files::Pulls,
    /// Files going up to the workspace, and how many bytes of the one the server holds.
    uploads: crate::files::Uploads,
    uploaded: u64,
    /// The forwards the server holds for this connection (`ClientMsg::Forwards`, 1.24): none
    /// before the first report, so an empty list is never sent.
    #[cfg(target_os = "macos")]
    forwards_sent: Vec<(u16, u16)>,
    /// The machine the workspace is on, as Desktop names it, or none for this one: what the
    /// offer of a newer Cellix says it's ready on (#109).
    pub(crate) offer_machine: Option<String>,
    /// No offer while the workspace's server is being restarted, nor till Desktop has said
    /// where the workspace is (`offer_machine`).
    pub(crate) offer_paused: bool,
    /// Where the offer stands on the bar as last drawn.
    offer_at: Option<offer::Placed>,
    /// The offer was pressed: Desktop restarts the workspace's server.
    pub(crate) restart_asked: bool,
    /// The restart running, or waiting on the person, is the offer's: it starts Desktop's own
    /// Cellix in the old one's place (`cellix server restart --start`).
    pub(crate) offer_restarting: bool,
    /// The offer's restart was done: a server older than Desktop's since is one an older
    /// Cellix's window started again, which is said in the offer's place (`offer::again`).
    pub(crate) offer_restarted: bool,
    /// A press on the offer, whose release isn't the server's either.
    offer_pressed: bool,
    /// The bar's words measured as the rasterizer sets them, for the cells and font it has.
    offer_measure: Option<((CellPixels, String), cellix_render::FontMeasure)>,
    #[cfg(target_os = "macos")]
    pub(crate) browser: crate::browser::Browser,
}

#[cfg(target_os = "macos")]
impl Drop for CellixView {
    fn drop(&mut self) {
        self.browser.detach_profile();
    }
}

impl CellixView {
    pub fn new(theme: Option<String>, remote: bool) -> Self {
        Self {
            link: None,
            window: window_id(),
            mirror: grid::Mirror::new(),
            unacked: None,
            painted: false,
            shown_ack: None,
            frame_dialog: None,
            seen_dialog: None,
            ever_painted: false,
            desktop_over: false,
            seen_paint: false,
            sent_covered: None,
            came_back: false,
            held: ledger::Held::new(),
            paint: GridPaint::new(CellPixels::new(16, 36, 36)),
            motion: true,
            open_settings: false,
            layout: None,
            last_area: None,
            sent: None,
            keyboard: cellix_wire::Keyboard {
                mac: cfg!(target_os = "macos"),
                ..Default::default()
            },
            bindings: Default::default(),
            shortcut_actions: false,
            recording_shortcut: false,
            keyboard_changed: false,
            import_vscode: false,
            settings: Settings::default(),
            welcome: None,
            summary: None,
            title: None,
            pointer: Pointer::Default,
            stale: true,
            light: false,
            focused: true,
            held_button: false,
            last_pointer: None,
            pointer_mods: Default::default(),
            wheel: (0., 0.),
            blink_since: Instant::now(),
            heard: Vec::new(),
            wake: Arc::new(OnceLock::new()),
            theme,
            remote,
            route: state_route::Route::new(),
            offer_machine: None,
            offer_paused: true,
            offer_at: None,
            restart_asked: false,
            offer_pressed: false,
            offer_restarting: false,
            offer_restarted: false,
            offer_measure: None,
            #[cfg(target_os = "macos")]
            forwards_sent: Vec::new(),
            pulls: crate::files::Pulls::new(crate::files::cache()),
            uploads: Default::default(),
            uploaded: 0,
            #[cfg(target_os = "macos")]
            browser: Default::default(),
        }
    }

    /// What a reply about files does: a path to open here, on a local link; or a piece of a file
    /// on another machine, copied into the cache and then revealed, opened or kept.
    fn files_reply(&mut self, reply: cellix_wire::files::Reply) {
        use crate::files::{Step, keep, open_locally, risky};
        use cellix_wire::files::{Open, Reply};
        if let Reply::Open { action, target } = &reply {
            // Only this computer's own server names a path of this computer's.
            if !self.remote && !matches!(action, Open::Download | Open::Unknown) {
                let path = std::path::Path::new(target);
                // A page opens as any file does, with the app that shows it.
                let action = if *action == Open::Browser {
                    Open::DefaultApp
                } else {
                    *action
                };
                if path.is_absolute() && !(action == Open::DefaultApp && risky(path)) {
                    let _ = open_locally(action, path);
                }
            }
            return;
        }
        if let Reply::Written { id, bytes, .. } = &reply {
            // Only the upload that's going up counts its bytes: a late reply to another is not it.
            if self.uploads.is_going(*id) {
                self.uploaded = *bytes;
            }
        }
        let steps = self.uploads.reply(&reply);
        self.apply_uploads(steps);
        if let Reply::Offer { name, .. } = &reply {
            self.heard
                .push(Heard::Said(format!("Copying {name} to this computer…")));
        }
        for step in self.pulls.reply(reply) {
            match step {
                Step::Send(request) => {
                    self.send(&ClientMsg::Files(request));
                }
                Step::Progress { .. } => {}
                Step::Note(note) => self.heard.push(Heard::Said(note)),
                Step::Failed(why) => self.heard.push(Heard::Said(why)),
                Step::Ready { action, path } => {
                    let said = match action {
                        Open::Download => crate::files::downloads()
                            .and_then(|folder| keep(&path, &folder))
                            .map(|landed| {
                                let _ = open_locally(Open::Reveal, &landed);
                                format!("Downloaded {}", landed.display())
                            })
                            .unwrap_or_else(|e| format!("Couldn't keep the download: {e}")),
                        Open::DefaultApp if risky(&path) => format!(
                            "Won't open {} automatically: it can run code. Revealed instead",
                            path.display()
                        ),
                        Open::Reveal | Open::DefaultApp => {
                            let action = if action == Open::DefaultApp && risky(&path) {
                                Open::Reveal
                            } else {
                                action
                            };
                            match open_locally(action, &path) {
                                Ok(()) => copy_notice(&path, action == Open::Reveal),
                                Err(e) => format!("Couldn't open it: {e}"),
                            }
                        }
                        // A page is shown by the system's browser, the app that opens a
                        // web page; nothing it carries runs outside it.
                        Open::Browser => match open_locally(Open::DefaultApp, &path) {
                            Ok(()) => copy_notice(&path, false),
                            Err(e) => format!("Couldn't open it: {e}"),
                        },
                        Open::Unknown => String::new(),
                    };
                    if matches!(action, Open::DefaultApp) && risky(&path) {
                        let _ = open_locally(Open::Reveal, &path);
                    }
                    if !said.is_empty() {
                        self.heard.push(Heard::Said(said));
                    }
                }
            }
        }
    }

    /// Whether the server takes a file in pieces, which a drop of one over 20 MB needs.
    pub fn uploads_files(&self) -> bool {
        self.welcome()
            .is_some_and(|w| w.minor >= cellix_wire::files::SINCE)
    }

    /// An upload of `size` bytes with `sent` of them held, for a scene to picture.
    #[cfg(feature = "visual")]
    pub fn picture_upload(&mut self, name: &str, size: u64, sent: u64) {
        self.uploads = crate::files::Uploads::picture(name, size);
        self.uploaded = sent;
    }

    /// Files dropped to go up to the workspace.
    pub fn upload(&mut self, paths: Vec<std::path::PathBuf>) {
        // One already going up keeps the bytes it has: the banner doesn't fall back to nothing.
        if !self.uploads.busy() {
            self.uploaded = 0;
        }
        let steps = self.uploads.add(paths);
        self.apply_uploads(steps);
    }

    /// The folder the file going up lands in, once the server has said.
    pub fn upload_to(&self) -> Option<String> {
        self.uploads.going_to().map(str::to_owned)
    }

    /// What's being copied down: its name, the bytes here and the whole where it's known.
    pub fn download_progress(&self) -> Option<(String, u64, Option<u64>)> {
        self.pulls
            .progress()
            .map(|(name, here, whole)| (name.to_owned(), here, whole))
    }

    /// The person cancelled the copy: what's here is removed and the server told to stop.
    pub fn cancel_download(&mut self) {
        if let Some(request) = self.pulls.cancel() {
            self.send(&ClientMsg::Files(request));
            self.heard
                .push(Heard::Said("Cancelled the copy".to_string()));
        }
    }

    /// The person cancelled the upload.
    pub fn cancel_upload(&mut self) {
        let steps = self.uploads.cancel();
        self.apply_uploads(steps);
    }

    /// The file going up, with how much of it the server has and its size, for a progress line.
    pub fn upload_progress(&self) -> Option<(String, u64, u64)> {
        self.uploads
            .progress(self.uploaded)
            .map(|(name, sent, size)| (name.to_string(), sent, size))
    }

    fn apply_uploads(&mut self, steps: Vec<crate::files::UpStep>) {
        for step in steps {
            match step {
                crate::files::UpStep::Send(request) => {
                    self.send(&ClientMsg::Files(request));
                }
                crate::files::UpStep::Said(said) => self.heard.push(Heard::Said(said)),
            }
        }
    }

    /// Desktop's own version, which it installs on a workspace's machine: what the offer says
    /// is ready (#109).
    pub(crate) fn mine() -> &'static str {
        env!("CARGO_PKG_VERSION")
    }

    /// Whether the workspace's server is older than Desktop's own Cellix, so its bar offers a
    /// restart into it: once connected, and not while it's being restarted.
    pub(crate) fn offers_newer(&self) -> bool {
        !self.stale
            && !self.offer_paused
            && self
                .welcome
                .as_ref()
                .is_some_and(|w| offer::offered(Self::mine(), &w.version))
    }

    /// The offer as last drawn: its words before Restart Server, and its row and columns.
    #[cfg(any(test, feature = "visual"))]
    pub(crate) fn offer_drawn(&self) -> Option<(&str, u16, u16, u16)> {
        self.offer_at
            .as_ref()
            .map(|o| (o.said.as_str(), o.y, o.at, o.end))
    }

    /// What the offer's placing saw on the grid last received, for a test that finds none.
    #[cfg(all(test, unix, feature = "cli-smoke"))]
    pub(crate) fn offer_explained(&self) -> String {
        match (&self.offer_measure, self.grid()) {
            (Some((_, measure)), Some(grid)) => offer::explain(
                grid,
                measure,
                &offer::words(Self::mine(), self.offer_machine.as_deref()),
            ),
            _ => "nothing measured".into(),
        }
    }

    /// Whether `at`, on the grid, is on the offer as last drawn.
    fn on_offer(&self, (x, y): (f32, f32)) -> bool {
        self.offer_at.as_ref().is_some_and(|o| {
            o.press && y.floor() as u16 == o.y && x >= f32::from(o.at) && x < f32::from(o.end)
        })
    }

    pub(crate) fn native_browser(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            !self.remote || self.browser.uses_ssh()
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    /// The display a server lays this view out for.
    fn display(&self) -> Display {
        let size = self.settings.font.scale(self.settings.interface_size);
        let line = (36. * size).round() as usize;
        let layout = self.layout.unwrap_or(Layout {
            origin: Pos2::ZERO,
            cell: CellPixels::new(
                (16. * size).round() as usize,
                (line as f32 * self.settings.rows_tall).round() as usize,
                line,
            ),
            cols: 100,
            rows: 32,
            under: 0,
            scale: 2.,
        });
        Display {
            cols: layout.cols,
            rows: layout.rows,
            cell: Some((layout.cell.width as u16, layout.cell.row as u16)),
            scale: layout.scale,
            interface_size: self.settings.interface_size,
            font: Some(self.settings.font.clone()),
            motion: Some(self.settings.motion),
            smooth: Some(self.settings.smooth),
            cursor_blink: Some(self.settings.cursor_blink),
            notify: None,
            keyboard: None,
            rows_tall: layout.cell.row as f32 / layout.cell.line as f32,
            tier: Tier::Desktop,
            light: Some(self.light),
            background: None,
            theme: self.theme.clone(),
            link: if self.remote {
                Reach::Remote
            } else {
                Reach::Local
            },
            wheel_lines: 3,
            machine: Some(machine_name()),
            window: Some(self.window),
        }
    }

    /// Takes on a new link for `generation`, letting the old one go, and says hello on it:
    /// to `identity`'s server only, where one is named.
    pub fn connect(&mut self, link: Link, identity: Option<&str>) {
        #[cfg(target_os = "macos")]
        self.browser.reset_actions();
        self.restart_blink();
        self.state_reconnect();
        self.link = Some(link);
        self.unacked = None;
        self.painted = false;
        self.shown_ack = None;
        self.came_back = false;
        self.frame_dialog = None;
        self.seen_dialog = None;
        self.sent_covered = None;
        self.welcome = None;
        self.shortcut_actions = false;
        self.recording_shortcut = false;
        self.stale = true;
        self.summary = None;
        self.pointer = Pointer::Default;
        self.held.clear();
        self.focused = true;
        self.held_button = false;
        self.last_pointer = None;
        self.pointer_mods = Default::default();
        self.wheel = (0., 0.);
        let hello = ClientMsg::Hello(Hello {
            major: cellix_wire::MAJOR,
            minor: cellix_wire::MINOR,
            version: env!("CARGO_PKG_VERSION").into(),
            client: ClientKind::Desktop,
            runtime: identity.map(str::to_owned),
            display: Display {
                keyboard: Some(self.keyboard.clone()),
                ..self.display()
            },
            caps: Caps {
                grid_history: true,
                regions: true,
                browser: self.native_browser(),
                bitmaps: true,
                clipboard_read: true,
                files: true,
                state: self.state_offer(),
                acks_shown: true,
                // Says when the person can't see it (#185), and stands covered until it says not.
                covers: true,
                // Its Notifications page stays Go to Tab in 0.40 (#172).
                list_answers: false,
            },
        });
        self.sent = Some(self.display());
        self.send(&hello);
    }

    /// Lets the link go, keeping the last frame, stale.
    pub fn disconnect(&mut self, generation: u64) {
        if self
            .link
            .as_ref()
            .is_some_and(|l| l.generation() == generation)
        {
            self.link = None;
            self.stale = true;
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn cut_transport(&mut self) {
        self.link.as_mut().unwrap().kill_child();
    }

    pub fn generation(&self) -> Option<u64> {
        self.link.as_ref().map(Link::generation)
    }

    /// The wake a link's reader thread calls.
    pub fn waker(&self) -> impl Fn() + Send + Sync + 'static {
        let wake = self.wake.clone();
        move || {
            if let Some(ctx) = wake.get() {
                ctx.request_repaint();
            }
        }
    }

    pub fn options(&self, armor: bool) -> StreamOptions {
        StreamOptions {
            deflate: self.remote,
            armor,
        }
    }

    /// Whether the person can't see this view: not painted since the last poll (behind, hidden,
    /// minimised), or painted with something over it or its grid not whole on the screen, or
    /// in a window without the focus, where another app may lie over it and egui can't know.
    /// Where it errs, it errs covered (#185).
    pub fn covered(&self, ctx: &Context, painted: bool) -> bool {
        !painted
            || !self.seen_paint
            || !ctx.input(|i| i.focused)
            || ctx.input(|i| i.viewport().minimized == Some(true))
    }

    /// The server hasn't been told what the last paint proved (it is painted, so the answer
    /// is `covered` of it): the next update says so.
    fn covered_unsaid(&self, ctx: &Context) -> bool {
        (self.welcome.as_ref()).is_some_and(|w| w.minor >= cellix_wire::COVERED_SINCE)
            && self.sent_covered != Some(self.covered(ctx, true))
    }

    /// Something of Desktop's own is over what the next `show` paints.
    pub fn cover(&mut self, over: bool) {
        self.desktop_over |= over;
    }

    fn say_covered(&mut self, ctx: &Context, painted: bool) {
        if let Some(minor) = self.welcome.as_ref().map(|w| w.minor) {
            self.say_covered_to(ctx, painted, minor);
        }
    }

    /// Says `Covered` when it changed, to a server that reads it.
    fn say_covered_to(&mut self, ctx: &Context, painted: bool, minor: u16) {
        if minor < cellix_wire::COVERED_SINCE {
            return;
        }
        let covered = self.covered(ctx, painted);
        if self.sent_covered != Some(covered) {
            self.sent_covered = Some(covered);
            self.send(&ClientMsg::Covered(covered));
        }
    }

    /// Whether the grid it shows has a dialog up: the last frame names its placement, or,
    /// from a server before 1.27, a region of the grid is one.
    fn dialog_up(&self) -> bool {
        self.frame_dialog.is_some()
            || (self.mirror.seq() != 0
                && (self.mirror.grid().regions().iter())
                    .any(|r| r.kind == cellix_render::RegionKind::Dialog))
    }

    pub(crate) fn send(&mut self, msg: &ClientMsg) -> bool {
        // A window drawn from data takes the person's input itself.
        if self.state_input(msg) {
            return true;
        }
        // Read from the person's system in this update: how long the dialog had stood
        // painted where they see it.
        if matches!(msg, ClientMsg::Input(_))
            && let Some((dialog, since)) = self.seen_dialog
            && let Some(link) = self.link.as_mut()
        {
            let ms = u32::try_from(since.elapsed().as_millis()).unwrap_or(u32::MAX);
            link.send(&ClientMsg::Seen { dialog, ms });
        }
        self.link.as_mut().is_some_and(|link| link.send(msg))
    }

    pub fn take_summary(&mut self) -> Option<Summary> {
        self.summary.take()
    }

    /// Whether the workspace's server is starting and hasn't answered yet: the bridge says so
    /// when it takes a moment.
    pub fn server_starting(&self) -> bool {
        self.welcome.is_none()
            && self
                .link
                .as_ref()
                .is_some_and(|link| link.said(b"\x1b]777;cellix;1;starting\x1b\\"))
    }

    pub fn welcome(&self) -> Option<&Welcome> {
        self.welcome.as_ref()
    }

    pub fn grid(&self) -> Option<&Grid> {
        if self.route.shown {
            return self.route.drawn.as_ref();
        }
        (self.mirror.seq() != 0).then(|| self.mirror.grid())
    }

    pub fn stale(&self) -> bool {
        self.stale || self.grid().is_none()
    }

    /// Takes in what the link brought, and says what the holder must act on.
    pub fn poll(&mut self, ctx: &Context) -> Vec<Heard> {
        // Whether the person could see the frame painted in the last update, said ahead of
        // the acknowledgement that goes with it.
        self.say_covered(ctx, self.painted);
        // The frame painted in the last update, its input gone now.
        if let Some(seq) = self.shown_ack.take() {
            self.send(&ClientMsg::Ack { seq });
        }
        self.wake.get_or_init(|| ctx.clone());
        let mut ack = None;
        while let Some(msg) = self.link.as_mut().and_then(Link::recv) {
            let Some(msg) = self.take_state(msg) else {
                continue;
            };
            match msg {
                ServerMsg::Welcome(welcome) => {
                    // The first word after it: whether this window can be seen.
                    self.say_covered_to(ctx, self.painted, welcome.minor);
                    #[cfg(target_os = "macos")]
                    self.browser.bind_project(&welcome.folder);
                    // A replacement connection has a fresh view. Keep the
                    // person's decision about this window's page in effect.
                    #[cfg(target_os = "macos")]
                    if self.browser.taken() && self.native_browser() && welcome.minor >= 3 {
                        self.send(&ClientMsg::Command(cellix_wire::WireCommand::BrowserTaken(
                            true,
                        )));
                    }
                    #[cfg(target_os = "macos")]
                    if self.remote
                        && let Some(load) = self.browser.load_profile(welcome.minor)
                    {
                        self.send(&ClientMsg::Profile(load));
                    }
                    self.welcome = Some(welcome.clone());
                    self.heard.push(Heard::Welcomed(welcome));
                }
                ServerMsg::Refused(refused) => self.heard.push(Heard::Refused(refused)),
                ServerMsg::Frame(frame) => {
                    // Never apply a delta from a new connection to the last one's
                    // grid, even if their sequence numbers happen to match.
                    if self.welcome().is_none() {
                        continue;
                    }
                    if self.stale && frame.base != 0 {
                        self.send(&ClientMsg::Redraw);
                        continue;
                    }
                    let dialog = frame.dialog;
                    match self.mirror.apply(frame, &self.held) {
                        Ok(seq) => {
                            self.stale = false;
                            self.route.shown = false;
                            self.frame_dialog = dialog;
                            ack = Some(seq);
                        }
                        Err(_) => {
                            self.stale = true;
                            self.send(&ClientMsg::Redraw);
                        }
                    }
                }
                // A state window draws a picture once its bitmap is held, and no more once
                // it's let go of: either is a change to what it draws.
                ServerMsg::Bitmap(head) => {
                    let _ = self.held.take(head);
                    self.route.dirty = true;
                }
                ServerMsg::ForgetBitmaps(ids) => {
                    self.held.forget(&ids);
                    self.route.dirty = true;
                }
                ServerMsg::Pointer(pointer) => self.pointer = pointer,
                ServerMsg::Title(title) => self.title = Some(title),
                ServerMsg::Files(reply) => self.files_reply(reply),
                #[cfg(target_os = "macos")]
                ServerMsg::Browser { url, driver } if self.native_browser() => {
                    self.browser.request(url, driver)
                }
                ServerMsg::Browser { .. } => {}
                #[cfg(target_os = "macos")]
                ServerMsg::BrowserAction(task) if self.native_browser() => {
                    if let Some(answer) = self.browser.start(task) {
                        self.send(&ClientMsg::Command(answer));
                    }
                }
                ServerMsg::BrowserAction(_) => {}
                ServerMsg::Clipboard(text) => self.heard.push(Heard::Clipboard(text)),
                ServerMsg::ReadClipboard { id } => self.heard.push(Heard::ReadClipboard(id)),
                ServerMsg::Notify { title, body, .. } => {
                    self.heard.push(Heard::Notify { title, body })
                }
                ServerMsg::Summary(mut summary) => {
                    if let Some(prior) = &self.summary {
                        summary.carry_announcements(prior);
                    }
                    // Show Compass, as the server's view now has it: a window drawn from
                    // data opens or closes its own page to match (#115 step 5).
                    self.state_compass(summary.compass);
                    self.state_waiting(&summary);
                    self.summary = Some(summary);
                }
                ServerMsg::Said(said) => self.heard.push(Heard::Said(said)),
                ServerMsg::Display(change) => self.settle(change),
                ServerMsg::Bye { reason } => self.heard.push(Heard::Bye(reason)),
                ServerMsg::View(facts) => {
                    self.shortcut_actions = facts.shortcut_actions;
                    self.recording_shortcut = facts.recording_shortcut;
                }
                ServerMsg::Profile(reply) => {
                    #[cfg(target_os = "macos")]
                    if self.remote {
                        self.browser.profile_reply(reply);
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = reply;
                }
                // Taken by the state route above.
                ServerMsg::StateStart(_)
                | ServerMsg::Snapshot(_)
                | ServerMsg::Delta(_)
                | ServerMsg::Reply(_)
                | ServerMsg::StoredPaste { .. }
                | ServerMsg::Transfer(_)
                | ServerMsg::Workspace(_)
                // It answers nothing from its Notifications in 0.40 (#172).
                | ServerMsg::ListAnswered { .. }
                | ServerMsg::NotStopped { .. }
                // Answers only the Shutdown of `cellix server restart`, which Desktop
                // runs rather than sends.
                | ServerMsg::Staying { .. }
                // Only `cellix server stop` asks to stop whatever runs, so only it is told.
                | ServerMsg::Ended { .. }
                | ServerMsg::Unknown => {}
                // A Ports row's Stop forwarding: this window's tunnel cancels its route.
                #[cfg(target_os = "macos")]
                ServerMsg::StopForward(port) => self.browser.stop_forward(port),
                #[cfg(not(target_os = "macos"))]
                ServerMsg::StopForward(_) => {}
            }
        }
        // What came is drawn now, so the grid read before the next paint is the window's.
        self.draw_state();
        // The last frame taken is acknowledged once it's painted (`show`), where this view is
        // on the screen, and at once where it isn't: the server sends the next as it is then.
        self.say_covered(ctx, self.painted);
        let shown = std::mem::take(&mut self.painted);
        self.came_back = !shown && self.ever_painted;
        // Not painted since the last poll: behind, or minimised. Nothing of it is seen.
        if !shown || self.covered(ctx, shown) {
            self.seen_dialog = None;
            self.state_unseen();
        }
        if let Some(seq) = ack {
            self.unacked = Some(seq);
            ctx.request_repaint();
        }
        if !shown && let Some(seq) = self.unacked.take() {
            self.send(&ClientMsg::Ack { seq });
        }
        if let Some(status) = self.link.as_mut().and_then(Link::ended) {
            let stderr = self
                .link
                .take()
                .map(|link| link.stderr())
                .unwrap_or_default();
            self.stale = true;
            self.heard.push(Heard::Ended { status, stderr });
        } else if self.link.as_ref().is_some_and(Link::closed) {
            self.stale = true;
            ctx.request_repaint_after(Duration::from_millis(20));
        }
        #[cfg(target_os = "macos")]
        // Browser requests can precede the first grid. Only dropping
        // the connection invalidates them.
        if self.link.as_ref().is_none_or(Link::closed) {
            self.browser.profile_disconnected(ctx);
            self.browser.reset_actions();
            self.forwards_sent.clear();
        } else {
            if self.remote
                && let Some(request) = self.browser.sync_profile(ctx)
                && !self.send(&ClientMsg::Profile(request))
            {
                self.browser.profile_disconnected(ctx);
            }
            for reply in self.browser.replies() {
                self.send(&ClientMsg::Command(reply));
            }
            self.report_forwards();
        }
        std::mem::take(&mut self.heard)
    }

    /// Tells a 1.24 server which remote ports this window forwards, when that changes, for its
    /// Ports list. An older server is never sent it.
    #[cfg(target_os = "macos")]
    fn report_forwards(&mut self) {
        if !self.remote
            || self
                .welcome()
                .is_none_or(|w| w.minor < cellix_wire::FORWARDS_SINCE)
        {
            return;
        }
        let forwards = self.browser.forwards();
        if self.forwards_sent == forwards {
            return;
        }
        let list = forwards
            .iter()
            .map(|&(remote, local)| cellix_wire::Forward { remote, local })
            .collect();
        if self.send(&ClientMsg::Forwards(list)) {
            self.forwards_sent = forwards;
        }
    }

    /// The server may be on another machine with completely different
    /// settings, or be an older version that broadcasts changes.
    fn settle(&mut self, change: DisplayChange) {
        self.open_settings |= change.open_settings == Some(true);
        self.import_vscode |= change.import_vscode == Some(true);
        if let Some(keys) = change.keyboard {
            self.keyboard.keybindings = keys.keybindings;
            self.keyboard.keymap = keys.keymap;
            self.keyboard.vscode_imported = keys.vscode_imported;
            self.bindings = cellix_components::keys::Bindings::new(&self.keyboard.keybindings);
            self.keyboard_changed = true;
        }
    }

    pub(crate) fn set_keyboard(&mut self, keys: &cellix_wire::Keyboard) {
        if self.keyboard_changed || self.keyboard == *keys {
            return;
        }
        self.keyboard = keys.clone();
        self.bindings = cellix_components::keys::Bindings::new(&keys.keybindings);
        if self.link.is_some() && self.welcome().is_none_or(|w| w.minor >= 9) {
            self.send(&ClientMsg::Command(cellix_wire::WireCommand::Keyboard(
                keys.clone(),
            )));
        }
    }

    pub(crate) fn update_keyboard(&mut self, library: &mut cellix_desktop::Library) {
        if std::mem::take(&mut self.keyboard_changed) {
            library.keyboard = self.keyboard.clone();
        }
        if std::mem::take(&mut self.import_vscode) {
            let data = library
                .vscode_folder
                .as_deref()
                .map(cellix_components::vscode_import::read_folder)
                .and_then(|import| {
                    if let Some(blink) = import
                        .settings
                        .get("cursor_blink")
                        .and_then(|v| v.as_bool())
                    {
                        library.appearance.cursor_blink = blink;
                    }
                    serde_json::to_string(&import).ok()
                });
            self.send(&ClientMsg::Command(cellix_wire::WireCommand::Imported(
                data,
            )));
        }
    }

    pub fn configure(&mut self, settings: &Settings, theme: cellix_desktop::Theme) {
        let theme = theme.argument();
        if self.settings == *settings && self.theme.as_ref() == Some(&theme) {
            return;
        }
        if self.settings != *settings {
            self.settings = settings.clone();
            self.motion = settings.motion;
            self.paint.set_family(settings.font.resolved());
        }
        self.theme = Some(theme);
        self.route.dirty = true;
        // The Settings page covers the workspace. Its live programs still need
        // their new dimensions before this view is painted again.
        if let Some((outer, scale, base)) = self.last_area {
            self.fit(outer, scale, base);
        }
    }

    /// The height in points of a button's pill in a row of this view's grid: Open and Stop in
    /// the Ports list. It follows from the cell's size alone (a pane's height only moves the
    /// row by a pixel or two), so it is known before the first paint.
    pub fn pill_height(&self, scale: f32, base: egui::Vec2) -> f32 {
        let outer = Rect::from_min_size(pos2(0., 0.), vec2(1000., 1000.));
        let cell = lay_out(outer, scale, base, &self.settings).cell;
        let (top, foot) = cellix_render::button_in_row(cell.row as f32, cell.line as f32);
        (foot - top) / scale
    }

    /// Tell the server which display to draw for whenever its size or look changes.
    pub fn arrange(&mut self, ui: &Ui, outer: Rect, base: egui::Vec2) -> Layout {
        let light = !ui.visuals().dark_mode;
        self.route.dirty |= self.light != light;
        self.light = light;

        let scale = ui.ctx().pixels_per_point();
        self.fit(outer, scale, base)
    }

    fn fit(&mut self, outer: Rect, scale: f32, base: egui::Vec2) -> Layout {
        self.last_area = Some((outer, scale, base));
        let layout = lay_out(outer, scale, base, &self.settings);
        self.layout = Some(layout);
        self.paint.set_cell(layout.cell);
        let display = self.display();
        if self.welcome().is_some() && self.sent.as_ref() != Some(&display) {
            self.sent = Some(display.clone());
            self.state_resize();
            self.send(&ClientMsg::Resize(display));
            // Its buttons move, or might: their time starts again from the next paint.
            self.seen_dialog = None;
        }
        layout
    }

    pub fn show(&mut self, ui: &mut Ui, outer: Rect, base: egui::Vec2) {
        let layout = self.arrange(ui, outer, base);
        // Over it: Desktop's own modal or question, an open popup, a drag's ghost or the
        // find bar, or its ui disabled.
        let over = std::mem::take(&mut self.desktop_over)
            || !ui.is_enabled()
            || egui::Popup::is_any_open(ui.ctx())
            || desktop_covers(ui.ctx());
        self.seen_paint = false;
        let painter = ui.painter_at(outer);
        painter.rect_filled(outer, 0., ui.visuals().panel_fill);
        self.draw_state();
        let grid = if self.route.shown {
            self.route.drawn.as_ref()
        } else {
            (self.mirror.seq() != 0).then(|| self.mirror.grid())
        };
        let Some(grid) = grid else {
            return;
        };
        let mut shown = self.shown(grid);
        // An older server's bar has no offer of a newer Cellix: Desktop's own goes on it, on
        // what the server left blank (#109).
        self.offer_at = None;
        if self.offers_newer() {
            let family = self.settings.font.resolved().to_string();
            let key = (layout.cell, family);
            if self.offer_measure.as_ref().is_none_or(|(k, _)| *k != key) {
                let CellPixels { width, row, line } = layout.cell;
                let measure =
                    cellix_render::FontMeasure::for_family(width, row, &key.1).with_type_row(line);
                self.offer_measure = Some((key, measure));
            }
            let measure = &self.offer_measure.as_ref().unwrap().1;
            offer::clear_overlap(grid, measure, &mut shown);
            let machine = self.offer_machine.as_deref();
            let placed = match (&self.welcome, self.offer_restarted) {
                (Some(welcome), true) => {
                    offer::place_note(grid, measure, &offer::again(&welcome.version, machine))
                }
                _ => offer::place(grid, measure, &offer::words(Self::mine(), machine)),
            };
            if let Some(placed) = placed {
                let theme = cellix_components::theme::Theme::named(Some(if self.light {
                    "light"
                } else {
                    "dark"
                }));
                let hovered = !self.stale
                    && placed.press
                    && self.last_pointer.is_some_and(|(x, y)| {
                        y.floor() as u16 == placed.y
                            && x >= f32::from(placed.at)
                            && x < f32::from(placed.end)
                    });
                let mut with = shown.take().unwrap_or_else(|| grid.clone());
                offer::draw(
                    &mut with,
                    measure,
                    &placed,
                    (theme.text.fg, theme.accent),
                    hovered,
                );
                shown = Some(with);
                self.offer_at = Some(placed);
            }
        }
        self.paint.motion = self.motion;
        #[cfg(feature = "visual")]
        if std::env::var_os("EFRAME_SCREENSHOT_TO").is_some() {
            // The one-frame capture shows an open menu at rest.
            self.paint.motion = false;
        }
        self.paint.interactive = !self.stale;
        let drawn = self.paint.paint(
            &painter,
            layout.origin,
            shown.as_ref().unwrap_or(grid),
            layout.under,
        );
        // The person can see it only if the grid painted is the layout's whole size and lies
        // inside what is clipped, to a pixel's rounding.
        let whole = outer.width() > 0.
            && outer.height() > 0.
            && (grid.width(), grid.height()) == (layout.cols, layout.rows)
            && ui
                .clip_rect()
                .intersect(outer)
                .expand(1.)
                .contains_rect(drawn);
        // A tooltip isn't a popup to egui, nor is another floating area: a hover tip of
        // Desktop's lying over the grid covers what it lies over, and one beside it doesn't.
        let lies_over = ui.ctx().memory(|m| {
            m.areas().visible_layer_ids().iter().any(|layer| {
                layer.order >= egui::Order::Tooltip
                    && m.area_rect(layer.id).is_some_and(|r| r.intersects(drawn))
            })
        });
        self.seen_paint = whole && !over && !lies_over && !self.stale;
        // What this paint proved differs from what the server was told: the next update says
        // so, and it must come with nothing else to start it (a dialog closed, the window back).
        if self.covered_unsaid(ui.ctx()) {
            ui.ctx().request_repaint();
        }
        if self.stale {
            // The last frame, while the link is made again: dimmed, taking nothing.
            let wash = ui.visuals().panel_fill.gamma_multiply(0.45);
            painter.rect_filled(drawn, 0., wash);
        } else if let Some(next) = self.next_change(grid) {
            ui.ctx().request_repaint_after(next);
        }
        // Painted where the person sees it: a state window's question in it can be answered
        // (Codex's batch 8 review, 6), and Review's rows in it have been on the screen. By the
        // rule a frame's dialog stands seen by, and never else (#134).
        if self.stale || self.covered(ui.ctx(), true) {
            self.state_unseen();
        } else {
            self.state_presented();
            // Drawn again once a state window's dimmed button can be pressed.
            if let Some(at) = self.state_wake() {
                ui.ctx()
                    .request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
        // Painted: the frame it shows is acknowledged as the next update starts, once this
        // update's input has gone.
        self.painted = true;
        self.ever_painted = true;
        // The dialog painted here stands seen from its first paint; dimmed, nothing does.
        self.seen_dialog = match (
            self.frame_dialog.filter(|_| !self.stale && self.seen_paint),
            self.seen_dialog,
        ) {
            (Some(dialog), Some((seen, since))) if seen == dialog => Some((seen, since)),
            (Some(dialog), _) => Some((dialog, Instant::now())),
            (None, _) => None,
        };
        if let Some(seq) = self.unacked.take() {
            self.shown_ack = Some(seq);
            ui.ctx().request_repaint();
        }
    }

    /// The grid as it stands now on the client's own clock: the caret in its half of the
    /// blink and spinners at their step. None where it's the grid as sent.
    fn shown(&self, grid: &Grid) -> Option<Grid> {
        let blink = grid.blinks() && self.focused && !self.stale;
        let hidden = blink && !self.blink_shown();
        let step = grid
            .spinning
            .then(|| cellix_render::spinner::step_at(cellix_render::spinner::clock()));
        if !hidden && step.is_none_or(|s| s == 0) {
            return None;
        }
        let mut shown = grid.clone();
        if let Some(step) = step {
            shown.turn_to(step);
        }
        if hidden {
            shown.blink_to(false);
        }
        Some(shown)
    }

    fn blink_shown(&self) -> bool {
        (self.blink_since.elapsed().as_millis() / BLINK.as_millis()).is_multiple_of(2)
    }

    /// How long until what's shown changes on its own: the blink's next half or a spinner's
    /// next step.
    fn next_change(&self, grid: &Grid) -> Option<Duration> {
        let spin = grid
            .spinning
            .then(|| cellix_render::spinner::until_next(cellix_render::spinner::clock()));
        let blink = (grid.blinks() && self.focused).then(|| {
            let into = self.blink_since.elapsed().as_millis() % BLINK.as_millis();
            BLINK - Duration::from_millis(into as u64)
        });
        match (spin, blink) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The caret shows at once after the person does something, as in Cellix itself.
    pub fn restart_blink(&mut self) {
        self.blink_since = Instant::now();
    }

    #[cfg(any(test, all(feature = "visual", unix)))]
    pub fn layout(&self) -> Option<Layout> {
        self.layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    /// The offer waits while the server is being restarted, and while the link to it is stale:
    /// its words would be the server that's going's (#109 review). And till Desktop has said
    /// where the workspace is: one over SSH was offered for a draw as if it were here (#134).
    #[test]
    fn the_offer_waits_while_the_server_restarts_and_while_the_link_is_stale() {
        let mut view = CellixView::new(Some("dark".into()), false);
        view.welcome = Some(Welcome {
            major: cellix_wire::MAJOR,
            minor: cellix_wire::MINOR,
            version: "0.38.0".into(),
            runtime: "runtime-orchard".into(),
            view: 1,
            folder: "/orchard".into(),
        });
        view.stale = false;
        assert!(!view.offers_newer(), "offered before it's said where");
        view.offer_paused = false;
        assert!(view.offers_newer());
        view.offer_paused = true;
        assert!(!view.offers_newer(), "offered while its server restarts");
        view.offer_paused = false;
        view.stale = true;
        assert!(!view.offers_newer(), "offered on a stale link");
    }

    /// What is said to the person since last asked.
    fn said(view: &mut CellixView) -> Vec<String> {
        std::mem::take(&mut view.heard)
            .into_iter()
            .filter_map(|h| match h {
                Heard::Said(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    /// A late `Written` for an upload that was cancelled doesn't move the banner of the one
    /// that took its place.
    #[test]
    fn a_late_written_for_a_cancelled_upload_leaves_the_next_ones_banner_alone() {
        use cellix_wire::files::Reply;
        let dir = tempfile::tempdir().unwrap();
        let mut view = CellixView::new(None, true);
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, vec![1u8; 1000]).unwrap();
            path
        };
        view.upload(vec![file("one.bin")]);
        view.cancel_upload();
        view.upload(vec![file("two.bin")]);
        // The first was id 1, the one now going up is id 2.
        view.files_reply(Reply::Written {
            id: 1,
            bytes: 900,
            to: String::new(),
        });
        assert_eq!(view.upload_progress(), Some(("two.bin".into(), 0, 1000)));
        view.files_reply(Reply::Written {
            id: 2,
            bytes: 400,
            to: "docs".into(),
        });
        assert_eq!(view.upload_progress(), Some(("two.bin".into(), 400, 1000)));
    }

    /// Cancel on a copy to this computer stops it, removes what came, and says so; and what
    /// Reveal shows is said to be shown, not opened.
    #[test]
    fn cancelling_a_copy_to_this_computer_removes_it_and_says_so() {
        use cellix_wire::files::{Open, Reply};
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let mut view = CellixView::new(None, true);
        view.pulls = crate::files::Pulls::new(cache.clone());
        view.files_reply(Reply::Offer {
            id: 9,
            action: Open::Download,
            name: "big".into(),
        });
        view.files_reply(Reply::Entry {
            id: 9,
            path: String::new(),
            size: Some(100),
        });
        view.files_reply(Reply::Data {
            id: 9,
            bytes: vec![1; 40],
        });
        assert_eq!(
            view.download_progress(),
            Some(("big".into(), 40, Some(100)))
        );
        assert!(
            cache.read_dir().unwrap().count() > 0,
            "a partial copy is in the cache"
        );
        said(&mut view);
        view.cancel_download();
        assert_eq!(said(&mut view), ["Cancelled the copy"]);
        assert!(view.download_progress().is_none());
        assert_eq!(
            cache.read_dir().unwrap().count(),
            0,
            "nothing is left of it"
        );
        // Late data for it is nothing.
        view.files_reply(Reply::Data {
            id: 9,
            bytes: vec![1; 10],
        });
        assert!(view.download_progress().is_none());
        assert_eq!(
            copy_notice(std::path::Path::new("/c/x.txt"), true),
            "Showing a read-only copy of x.txt: changes made to it don't go back to the server"
        );
    }

    #[test]
    fn a_pane_is_laid_out_in_whole_device_pixels_at_any_scale() {
        let outer = Rect::from_min_size(pos2(200.5, 40.25), vec2(900., 600.));
        for scale in [1.0, 1.5, 2.0, 2.25] {
            let layout = lay_out(outer, scale, vec2(8., 18.), &Settings::default());
            let x = layout.origin.x * scale;
            let y = layout.origin.y * scale;
            assert!((x - x.round()).abs() < 0.01 && (y - y.round()).abs() < 0.01);
            assert_eq!(
                layout.cell.width,
                (8. * scale * 1.1).round() as usize,
                "a column at {scale}x"
            );
            let right = x + (layout.cols as usize * layout.cell.width) as f32;
            assert!(right <= (outer.max.x - GAP) * scale + 0.5);
            let foot = y + (layout.rows as usize * layout.cell.row + layout.under) as f32;
            assert!(foot <= (outer.max.y - FOOT) * scale + 0.5);
        }
    }

    #[test]
    fn desktop_import_of_110_keeps_the_0383_pixel_dimensions() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(".config/cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, r#"{"interface_size":110}"#).unwrap();
        let library =
            crate::Library::open(&home.path().join("desktop.json"), Some(home.path())).unwrap();
        assert_eq!(library.appearance, Settings::default());
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(1024., 680.));
        for scale in [1., 1.5, 2., 2.25] {
            let layout = lay_out(outer, scale, vec2(8., 18.), &library.appearance);
            let old = |points: f32| (points * scale * (110_f32 / 100.)).round() as usize;
            assert_eq!((layout.cell.width, layout.cell.line), (old(8.), old(18.)));
        }
    }

    #[test]
    fn taller_rows_fit_the_pane() {
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(900., 600.));
        let settings = Settings {
            rows_tall: 1.3,
            interface_size: 100,
            ..Default::default()
        };
        let layout = lay_out(outer, 2.0, vec2(8., 18.), &settings);
        assert_eq!(layout.cell.line, 40);
        assert!(layout.cell.row > 40);
        let nominal = (40. * 1.3f32).round() as usize;
        assert!(layout.cell.row.abs_diff(nominal) <= 3, "{layout:?}");
    }

    /// A child playing a server: Desktop says hello first, as a Desktop with its display,
    /// takes the welcome and the workspace's settings, applies a whole frame into the grid
    /// the server drew, and acknowledges it.
    #[cfg(unix)]
    #[test]
    fn a_view_says_hello_and_shows_the_frame_its_child_sends() {
        let dir = tempfile::tempdir().unwrap();
        let grid = fake::grid("code");
        let settings = ServerMsg::Display(DisplayChange {
            smooth: Some(true),
            motion: Some(false),
            rows_tall: Some(1.3),
            interface_size: Some(100),
            ..Default::default()
        });
        let said = fake::bytes(&[
            fake::welcome(&"a".repeat(32)),
            settings,
            fake::frame(&grid, 1),
        ]);
        std::fs::write(dir.path().join("said"), said).unwrap();
        crate::bootstrap::tests::executable(
            dir.path(),
            "server",
            "exec 3<&0\ncat <&3 > \"$1/heard\" 3<&- &\ncat \"$1/said\"\nexec sleep 30",
        );
        let mut command = std::process::Command::new(dir.path().join("server"));
        command.arg(dir.path());
        let ctx = Context::default();
        let mut view = CellixView::new(Some("dark".into()), false);
        let link = Link::spawn(command, 1, view.options(false), view.waker()).unwrap();
        view.connect(link, None);
        let heard = fake::until(&mut view, &ctx, |view, _| view.grid().is_some());
        assert!(
            matches!(&heard[..], [Heard::Welcomed(w)] if w.runtime == "a".repeat(32)),
            "{heard:?}"
        );
        assert_eq!(view.grid(), Some(&grid));
        assert!(!view.stale());
        assert_eq!(view.settings.rows_tall, 1.4);
        assert!(view.motion);
        let base = vec2(8., 18.);
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(1060., 680.));
        let first = view.fit(outer, 2., base);
        let mut changed = Settings::default();
        changed.font.points = 18;
        changed.interface_size = 125;
        changed.motion = false;
        changed.smooth = false;
        changed.cursor_blink = false;
        view.configure(&changed, cellix_desktop::Theme::Light);
        let next = view.layout.unwrap();
        assert!(next.cols < first.cols && next.rows < first.rows);
        assert_eq!(view.paint.cell(), next.cell);
        let deadline = Instant::now() + Duration::from_secs(10);
        let words = loop {
            let heard = std::fs::read(dir.path().join("heard")).unwrap_or_default();
            let words = fake::heard(&heard);
            if words.len() >= 5 || Instant::now() > deadline {
                break words;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let ClientMsg::Hello(hello) = &words[0] else {
            panic!("the first word is Hello: {words:?}");
        };
        assert_eq!(hello.client, ClientKind::Desktop);
        assert_eq!(hello.runtime, None);
        assert_eq!(hello.display.tier, Tier::Desktop);
        assert_eq!(hello.display.theme.as_deref(), Some("dark"));
        // Not painted: covered, said ahead of the acknowledgement (#185).
        assert_eq!(words[1], ClientMsg::Covered(true));
        assert_eq!(words[2], ClientMsg::Ack { seq: 1 });
        let Some(ClientMsg::Resize(display)) = words.get(4) else {
            panic!("the covered view did not resize: {words:?}")
        };
        assert_eq!(display.theme.as_deref(), Some("light"));
        assert_eq!(display.font.as_ref(), Some(&changed.font));
        assert_eq!(display.interface_size, 125);
        assert_eq!((display.cols, display.rows), (next.cols, next.rows));
        assert_eq!(display.cursor_blink, Some(false));
        assert_eq!((display.motion, display.smooth), (Some(false), Some(false)));
    }

    #[cfg(unix)]
    #[test]
    fn a_delta_cannot_replace_the_last_frame_on_reconnect() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let token = "b".repeat(32);
        let connect = |view: &mut CellixView, generation| {
            let (client, mut server) = UnixStream::pair().unwrap();
            let link = Link::over(
                client.try_clone().unwrap(),
                client,
                generation,
                view.options(false),
                view.waker(),
            );
            view.connect(link, None);
            server
                .write_all(&fake::bytes(&[fake::welcome(&token)]))
                .unwrap();
            server
        };
        let code = fake::grid("code");
        let page = fake::grid("page");
        let mut first = connect(&mut view, 1);
        first
            .write_all(&fake::bytes(&[fake::frame(&code, 1)]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        let mut next = connect(&mut view, 2);
        view.disconnect(1);
        assert_eq!(view.generation(), Some(2));

        let mut delta = fake::frame(&page, 2);
        let ServerMsg::Frame(frame) = &mut delta else {
            unreachable!()
        };
        frame.base = 1;
        next.write_all(&fake::bytes(&[delta, ServerMsg::Said("after".into())]))
            .unwrap();
        fake::until(&mut view, &ctx, |_, heard| {
            heard.contains(&Heard::Said("after".into()))
        });
        assert!(view.stale());
        assert_eq!(view.grid(), Some(&code));
        next.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let read = || {
            let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut &next).unwrap() else {
                panic!("expected message")
            };
            cellix_wire::decode::<ClientMsg>(&bytes).unwrap()
        };
        assert!(matches!(read(), ClientMsg::Hello(_)));
        assert_eq!(read(), ClientMsg::Covered(true));
        assert_eq!(read(), ClientMsg::Redraw);
        next.write_all(&fake::bytes(&[fake::frame(&page, 3)]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        assert_eq!(view.grid(), Some(&page));
    }

    /// A link that ends says how, with what its child said on stderr, and the last frame
    /// stays, stale.
    #[cfg(unix)]
    #[test]
    fn a_link_that_ends_keeps_the_last_frame_and_says_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let grid = fake::grid("page");
        let said = fake::bytes(&[fake::welcome(&"b".repeat(32)), fake::frame(&grid, 1)]);
        std::fs::write(dir.path().join("said"), said).unwrap();
        crate::bootstrap::tests::executable(
            dir.path(),
            "server",
            "cat \"$1/said\"\necho 'cellix: the folder is gone' >&2\nexit 78",
        );
        let mut command = std::process::Command::new(dir.path().join("server"));
        command.arg(dir.path());
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let link = Link::spawn(command, 7, view.options(false), view.waker()).unwrap();
        view.connect(link, None);
        let heard = fake::until(&mut view, &ctx, |_, heard| {
            heard.iter().any(|h| matches!(h, Heard::Ended { .. }))
        });
        let Some(Heard::Ended { status, stderr }) = heard.last() else {
            panic!("{heard:?}");
        };
        assert_eq!(*status, 78);
        assert!(stderr.contains("the folder is gone"), "{stderr}");
        assert_eq!(view.grid(), Some(&grid));
        assert!(view.stale());
        assert_eq!(view.generation(), None);
    }

    /// A view on the screen acknowledges a frame once it has painted it, so the server never
    /// counts as shown what isn't on the screen yet; a view behind, or in a minimised window,
    /// takes no keys and acknowledges frames as they come, so it's current the moment it's
    /// shown (Codex's batch 8 review, 3).
    #[cfg(unix)]
    #[test]
    fn a_view_acknowledges_a_frame_once_painted_and_one_behind_as_it_comes() {
        use crate::wire_link::Link;
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let (client, mut server) = UnixStream::pair().unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            1,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let paint = |view: &mut CellixView| {
            let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, vec2(8., 18.)));
            out.textures_delta.clear();
        };
        // What the view has said since, waiting up to `wait` for the first word.
        let said = |server: &UnixStream, wait: Duration| {
            server.set_read_timeout(Some(wait)).unwrap();
            let mut words = Vec::new();
            while let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(&mut &*server) {
                words.push(cellix_wire::decode::<ClientMsg>(&bytes).unwrap());
                server
                    .set_read_timeout(Some(Duration::from_millis(50)))
                    .unwrap();
            }
            words
        };
        let acks = |words: &[ClientMsg]| -> Vec<u64> {
            words
                .iter()
                .filter_map(|w| match w {
                    ClientMsg::Ack { seq } => Some(*seq),
                    _ => None,
                })
                .collect()
        };
        // Sends frame `seq` and polls till the view takes it, painting between polls where
        // `on_screen`, as each update paints a tab in front.
        let frame = |server: &mut UnixStream, view: &mut CellixView, seq: u64, on_screen| {
            server
                .write_all(&fake::bytes(&[fake::frame(&fake::grid("code"), seq)]))
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                view.poll(&ctx);
                if view.mirror.seq() == seq {
                    return;
                }
                assert!(Instant::now() < deadline, "frame {seq} never came");
                if on_screen {
                    paint(view);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        server
            .write_all(&fake::bytes(&[
                fake::welcome(&"a".repeat(32)),
                fake::frame(&fake::grid("code"), 1),
            ]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        // Never painted yet: it's not on the screen, and acknowledges as it takes.
        assert_eq!(acks(&said(&server, Duration::from_secs(5))), [1]);
        paint(&mut view);
        // On the screen: the next frame taken isn't acknowledged till it's painted.
        frame(&mut server, &mut view, 2, true);
        assert_eq!(
            acks(&said(&server, Duration::from_millis(200))),
            Vec::<u64>::new()
        );
        paint(&mut view);
        // Sent once the update's own input has gone, as the next update starts.
        view.poll(&ctx);
        assert_eq!(acks(&said(&server, Duration::from_secs(5))), [2]);
        // Behind now, painted no more: the next poll acknowledges as it takes.
        view.poll(&ctx);
        frame(&mut server, &mut view, 3, false);
        assert_eq!(acks(&said(&server, Duration::from_secs(5))), [3]);
    }

    /// What #185's `Covered` tests share: a view over a socket pair, a server's Welcome of
    /// `minor` and a first frame, and an outer rectangle the grid fits exactly.
    #[cfg(unix)]
    struct Rig {
        ctx: Context,
        view: CellixView,
        server: std::os::unix::net::UnixStream,
        outer: Rect,
    }

    /// A pane that holds a grid of `want` columns and rows whole: the first, growing from the
    /// grid's own size, whose layout comes to them.
    #[cfg(unix)]
    fn pane_for(view: &CellixView, want: (u16, u16)) -> Rect {
        let probe = Rect::from_min_size(Pos2::ZERO, vec2(1600., 1200.));
        let cell = lay_out(probe, 1., vec2(8., 18.), &view.settings).cell;
        (0..400)
            .map(|extra| {
                let size = vec2(
                    f32::from(want.0) * cell.width as f32 + 2. * GAP + extra as f32,
                    f32::from(want.1) * cell.row as f32 + FOOT + extra as f32,
                );
                Rect::from_min_size(Pos2::ZERO, size)
            })
            .find(|r| {
                let l = lay_out(*r, 1., vec2(8., 18.), &view.settings);
                (l.cols, l.rows) == want
            })
            .expect("a pane that fits the grid")
    }

    #[cfg(unix)]
    fn rig(minor: u16) -> Rig {
        use crate::wire_link::Link;
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let (client, mut server) = UnixStream::pair().unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            1,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        let grid = fake::grid("code");
        server
            .write_all(&fake::bytes(&[
                fake::welcome_at(&"a".repeat(32), minor),
                fake::frame(&grid, 1),
            ]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        let outer = pane_for(&view, (grid.width(), grid.height()));
        Rig {
            ctx,
            view,
            server,
            outer,
        }
    }

    #[cfg(unix)]
    impl Rig {
        /// An update paints this view as the holder does: `how` runs inside the ui.
        fn paint(&mut self, how: impl FnOnce(&mut CellixView, &mut egui::Ui, Rect)) {
            let outer = self.outer;
            let view = &mut self.view;
            let mut how = Some(how);
            let mut out = self.ctx.run_ui(Default::default(), |ui| {
                if let Some(how) = how.take() {
                    how(view, ui, outer);
                }
            });
            out.textures_delta.clear();
        }

        /// A pass with the pointer at `at`, over a title with a long path in its hover tip;
        /// none: the pointer away.
        fn hover_tip(&mut self, at: Option<Pos2>) {
            for _ in 0..4 {
                let events = vec![match at {
                    Some(at) => egui::Event::PointerMoved(at),
                    None => egui::Event::PointerGone,
                }];
                let mut out = self.ctx.run_ui(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        if let Some(at) = at {
                            let title = Rect::from_center_size(at, vec2(60., 20.));
                            ui.interact(title, egui::Id::unique("title"), egui::Sense::hover())
                                .on_hover_text("Test guest › maven › /home/maven/dev/a/long/path");
                        }
                    },
                );
                out.textures_delta.clear();
            }
        }

        fn plain(&mut self) {
            self.paint(|view, ui, outer| view.show(ui, outer, vec2(8., 18.)));
        }

        /// What the view said since, as `covered true`, `covered false` and `ack n`.
        fn said(&mut self) -> Vec<String> {
            self.server
                .set_read_timeout(Some(Duration::from_millis(150)))
                .unwrap();
            let mut words = Vec::new();
            while let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(&mut &self.server) {
                match cellix_wire::decode::<ClientMsg>(&bytes).unwrap() {
                    ClientMsg::Covered(c) => words.push(format!("covered {c}")),
                    ClientMsg::Ack { seq } => words.push(format!("ack {seq}")),
                    _ => {}
                }
            }
            words
        }

        /// The next update starts: the view is polled once.
        fn poll(&mut self) -> Vec<String> {
            self.view.poll(&self.ctx);
            self.said()
        }
    }

    /// A view not painted since the last poll (behind another tab, hidden, minimised) is covered,
    /// and says so ahead of the acknowledgement that goes with its frame. Nothing before it said
    /// the other, so the first word after Welcome is this (#185).
    #[cfg(unix)]
    #[test]
    fn a_view_not_painted_says_covered_before_it_acknowledges() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        assert_eq!(rig.said(), ["covered true", "ack 1"]);
    }

    /// Painted plain, in a focused window, it says it's seen, ahead of the acknowledgement of the
    /// frame; and what it said stays said while nothing changes.
    #[cfg(unix)]
    #[test]
    fn a_view_painted_plain_says_uncovered_before_its_ack_and_only_when_it_changes() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.said();
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // A second plain update says nothing more.
        rig.plain();
        assert_eq!(rig.poll(), Vec::<String>::new());
    }

    /// The order is Covered, then the Ack of a frame the update painted.
    #[cfg(unix)]
    #[test]
    fn covered_goes_ahead_of_the_ack_of_the_frame_painted() {
        use std::io::Write;
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.said();
        rig.plain();
        rig.poll();
        rig.server
            .write_all(&fake::bytes(&[fake::frame(&fake::grid("code"), 2)]))
            .unwrap();
        // Frame 2 comes in an update that paints the view: its ack waits for its own paint.
        rig.plain();
        while rig.view.mirror.seq() != 2 {
            rig.view.poll(&rig.ctx);
            rig.plain();
        }
        rig.said();
        // Under Desktop's own modal now: said covered, before frame 2's ack.
        rig.paint(|view, ui, outer| {
            view.cover(true);
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true", "ack 2"]);
    }

    /// Each case of something over a painted view covers it, and it's uncovered again on a plain
    /// paint with no new frame between: the server starts its time again at the uncover.
    #[cfg(unix)]
    #[test]
    fn what_lies_over_a_painted_view_covers_it_and_going_away_uncovers_it() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.said();
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // A modal or question of Desktop's, as `draw` says it.
        set_desktop_covers(&rig.ctx, true);
        rig.plain();
        assert_eq!(rig.poll(), ["covered true"], "a modal of Desktop's");
        set_desktop_covers(&rig.ctx, false);
        rig.plain();
        assert_eq!(
            rig.poll(),
            ["covered false"],
            "the modal gone, no frame between"
        );
        // The folder picker and a question disable the ui under them.
        rig.paint(|view, ui, outer| {
            ui.disable();
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true"], "a disabled ui");
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // An open popup or menu, the drawer included.
        rig.paint(|view, ui, outer| {
            egui::Popup::open_id(ui.ctx(), egui::Id::unique("a-menu"));
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true"], "a popup");
        rig.paint(|view, ui, outer| {
            egui::Popup::close_id(ui.ctx(), egui::Id::unique("a-menu"));
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered false"]);
        // The find bar or a drag's ghost, which the holder says.
        rig.paint(|view, ui, outer| {
            view.cover(true);
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true"], "the find bar or a drag");
        // Then not painted at all: a background tab, then back.
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        assert_eq!(
            rig.poll(),
            ["covered true"],
            "not painted since the last poll"
        );
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"], "and back, with no new frame");
    }

    /// Codex's list: a window without the focus is covered (another app may lie over it and
    /// egui can't know), a pane with no width shows nothing, a grid not at the layout's size
    /// (a Resize in flight) or outside the clip is not wholly seen.
    #[cfg(unix)]
    #[test]
    fn a_view_seen_only_in_part_or_in_a_window_without_focus_is_covered() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.said();
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // No focus.
        let outer = rig.outer;
        let view = &mut rig.view;
        let mut out = rig.ctx.run_ui(
            egui::RawInput {
                focused: false,
                ..Default::default()
            },
            |ui| view.show(ui, outer, vec2(8., 18.)),
        );
        out.textures_delta.clear();
        assert_eq!(rig.poll(), ["covered true"], "no focus");
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // A pane with no width, as the browser's whole width leaves a session.
        rig.paint(|view, ui, outer| {
            let narrow = Rect::from_min_size(outer.min, vec2(0., outer.height()));
            view.show(ui, narrow, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true"], "a zero-width pane");
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // The grid at one size and the layout at another: a Resize in flight.
        rig.paint(|view, ui, outer| {
            let wider = Rect::from_min_size(outer.min, outer.size() + vec2(400., 0.));
            view.show(ui, outer.union(wider), vec2(8., 18.));
        });
        assert_eq!(
            rig.poll(),
            ["covered true"],
            "the old grid under a new layout"
        );
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // Clipped: the pane's children clip, and half of the grid lies outside.
        rig.paint(|view, ui, outer| {
            let mut half = outer;
            half.max.x = outer.center().x;
            ui.set_clip_rect(half);
            view.show(ui, outer, vec2(8., 18.));
        });
        assert_eq!(rig.poll(), ["covered true"], "half of it clipped");
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
    }

    /// A dialog closing, or the window coming back, may be all that happens: the paint that
    /// proves it asks for the update that says so, and that update sends Covered(false).
    #[cfg(unix)]
    #[test]
    fn a_paint_that_changes_what_is_seen_asks_for_the_update_that_says_it() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.said();
        rig.plain();
        rig.poll();
        rig.plain();
        // Nothing to say: nothing is asked for.
        assert!(!rig.view.covered_unsaid(&rig.ctx));
        assert_eq!(rig.poll(), Vec::<String>::new());
        // Under a modal: seen only in part. The update that says so is asked for, and it does.
        set_desktop_covers(&rig.ctx, true);
        rig.plain();
        assert!(
            rig.view.covered_unsaid(&rig.ctx),
            "covered, and nobody has said"
        );
        assert_eq!(rig.poll(), ["covered true"]);
        assert!(!rig.view.covered_unsaid(&rig.ctx));
        // The modal goes; one paint, no input, no new frame: the next update is asked for.
        set_desktop_covers(&rig.ctx, false);
        rig.plain();
        assert!(
            rig.view.covered_unsaid(&rig.ctx),
            "seen again, and nobody has said"
        );
        assert_eq!(rig.poll(), ["covered false"]);
        // A hidden tab, or a page, coming back into view with no new server frame: it was not
        // painted for an update, and said so; its first paint back asks for the update that
        // says it's seen, and that update sends Covered(false) by itself.
        rig.plain();
        assert_eq!(rig.poll(), Vec::<String>::new());
        assert_eq!(rig.poll(), ["covered true"], "behind");
        rig.plain();
        assert!(
            rig.view.covered_unsaid(&rig.ctx),
            "back in view, and nobody has said"
        );
        assert_eq!(rig.poll(), ["covered false"]);
    }

    /// Desktop's hover tip (the workspace title's, with its path) is an egui tooltip, not a
    /// popup, and the popup list stays empty: one lying over the grid covers it, so a card under
    /// it isn't read; the pointer away, it's seen again. One beside the grid covers nothing.
    #[cfg(unix)]
    #[test]
    fn a_hover_tip_lying_over_the_grid_covers_it_and_one_beside_it_does_not() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.ctx.all_styles_mut(|s| {
            s.interaction.tooltip_delay = 0.;
            s.interaction.show_tooltips_only_when_still = false;
        });
        rig.said();
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"]);
        // A real on_hover_text over the middle of the grid.
        rig.hover_tip(Some(rig.outer.center()));
        assert!(!egui::Popup::is_any_open(&rig.ctx), "no popup is open");
        rig.plain();
        assert_eq!(rig.poll(), ["covered true"], "a tip over the grid");
        // The pointer away: the tip is gone, the view seen again, with no new frame.
        rig.hover_tip(None);
        rig.plain();
        assert_eq!(rig.poll(), ["covered false"], "the tip gone");
        // A tip beside the grid, clear of it.
        rig.hover_tip(Some(rig.outer.right_top() + vec2(200., 10.)));
        rig.plain();
        assert_eq!(rig.poll(), Vec::<String>::new(), "a tip beside the grid");
    }

    /// In a split each side decides for itself: one painted plain, the other behind.
    #[cfg(unix)]
    #[test]
    fn in_a_split_each_view_says_its_own_covered() {
        let mut left = rig(cellix_wire::COVERED_SINCE);
        let mut right = rig(cellix_wire::COVERED_SINCE);
        left.said();
        right.said();
        left.plain();
        // The right one isn't painted (the other tab of the split is in front).
        assert_eq!(left.poll(), ["covered false"]);
        assert_eq!(right.poll(), Vec::<String>::new());
        assert!(right.view.covered(&right.ctx, false));
    }

    /// To a server older than 1.44 it says nothing: that would be an unknown message.
    #[cfg(unix)]
    #[test]
    fn an_older_server_is_sent_no_covered() {
        let mut rig = rig(cellix_wire::COVERED_SINCE - 1);
        rig.plain();
        rig.view.poll(&rig.ctx);
        rig.plain();
        let said = rig.said();
        assert!(!said.iter().any(|w| w.starts_with("covered")), "{said:?}");
    }

    /// The dialog's time under `Seen` runs only while the view is uncovered.
    #[cfg(unix)]
    #[test]
    fn a_dialogs_seen_time_stops_while_the_view_is_covered() {
        let mut rig = rig(cellix_wire::COVERED_SINCE);
        rig.view.frame_dialog = Some(7);
        rig.plain();
        assert!(rig.view.seen_dialog.is_some());
        rig.paint(|view, ui, outer| {
            view.cover(true);
            view.show(ui, outer, vec2(8., 18.));
        });
        assert!(
            rig.view.seen_dialog.is_none(),
            "covered, nothing stands seen"
        );
    }

    /// Input that came in the update a frame was painted in was decided under the picture
    /// before it: it reaches the server ahead of that frame's acknowledgement, so the server
    /// takes it against what was shown. And a view coming back from behind drops the input of
    /// the update it comes back in, which nobody saw it for (Codex's final recheck, 3).
    #[cfg(unix)]
    #[test]
    fn the_input_of_an_update_goes_before_its_frames_acknowledgement() {
        use crate::wire_link::Link;
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let (client, mut server) = UnixStream::pair().unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            1,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let paint = |view: &mut CellixView| {
            let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, vec2(8., 18.)));
            out.textures_delta.clear();
        };
        let typed = |view: &mut CellixView, text: &str| {
            view.events(
                &[egui::Event::Text(text.into())],
                true,
                true,
                (false, egui::Modifiers::NONE),
            );
        };
        // What the view has said, waiting up to `wait` for the first word.
        let said = |server: &UnixStream, wait: Duration| {
            server.set_read_timeout(Some(wait)).unwrap();
            let mut words = Vec::new();
            while let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(&mut &*server) {
                words.push(cellix_wire::decode::<ClientMsg>(&bytes).unwrap());
                server
                    .set_read_timeout(Some(Duration::from_millis(50)))
                    .unwrap();
            }
            words
        };
        // Input and acknowledgements, in the order they went.
        let order = |words: Vec<ClientMsg>| -> Vec<String> {
            (words.into_iter())
                .filter_map(|w| match w {
                    ClientMsg::Ack { seq } => Some(format!("ack {seq}")),
                    ClientMsg::Input(cellix_wire::Input::Text(text)) => Some(text),
                    _ => None,
                })
                .collect()
        };
        server
            .write_all(&fake::bytes(&[
                fake::welcome(&"a".repeat(32)),
                fake::frame(&fake::grid("code"), 1),
            ]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale());
        paint(&mut view);
        said(&server, Duration::from_secs(5));
        // An update on the screen: frame 2 comes, is painted, and n, typed under frame 1, goes.
        server
            .write_all(&fake::bytes(&[fake::frame(&fake::grid("code"), 2)]))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while view.mirror.seq() != 2 {
            view.poll(&ctx);
            assert!(Instant::now() < deadline, "frame 2 never came");
            if view.mirror.seq() != 2 {
                paint(&mut view);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        paint(&mut view);
        typed(&mut view, "n");
        view.poll(&ctx);
        paint(&mut view);
        assert_eq!(
            order(said(&server, Duration::from_secs(5))),
            ["n", "ack 2"],
            "n went after frame 2's acknowledgement"
        );
        // Behind for an update, then back: with no dialog up, what's typed in the update it's
        // back in goes to the editor (the person's call for 0.39).
        view.poll(&ctx);
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "x");
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "y");
        assert_eq!(
            order(said(&server, Duration::from_secs(5))),
            ["x", "y"],
            "a letter typed as it came back was lost"
        );
        // A dialog up: the update it's back in answers nothing, as nobody saw it yet.
        let mut dialog = fake::frame(&fake::grid("code"), 3);
        if let ServerMsg::Frame(frame) = &mut dialog {
            frame.dialog = Some(7);
        }
        server.write_all(&fake::bytes(&[dialog])).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while view.mirror.seq() != 3 {
            view.poll(&ctx);
            assert!(Instant::now() < deadline, "frame 3 never came");
            paint(&mut view);
            std::thread::sleep(Duration::from_millis(10));
        }
        view.poll(&ctx);
        paint(&mut view);
        said(&server, Duration::from_millis(200));
        view.poll(&ctx);
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "n");
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "z");
        assert_eq!(
            order(said(&server, Duration::from_secs(5))),
            ["z"],
            "n answered a dialog as it came back"
        );
    }

    /// A dialog stands seen from the paint that first shows it, not from the frame taken in
    /// behind: a view painted once, that took Save changes? while behind for 350 ms, says with
    /// the n typed once it's painted again that the dialog stood under 300 ms;
    /// painted on for 350 ms, it says 300 and more; and behind again, its time starts again
    /// from the paint it's back in (Codex's recheck of 0163907a, 4).
    #[cfg(unix)]
    #[test]
    fn a_dialog_stands_seen_only_from_the_paint_that_shows_it() {
        use crate::wire_link::Link;
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = Context::default();
        let mut view = CellixView::new(None, false);
        let (client, mut server) = UnixStream::pair().unwrap();
        let link = Link::over(
            client.try_clone().unwrap(),
            client,
            1,
            view.options(false),
            view.waker(),
        );
        view.connect(link, None);
        // A pane that holds the grid whole: the dialog is seen only on a paint that proves it.
        let code = fake::grid("code");
        let outer = pane_for(&view, (code.width(), code.height()));
        let paint = |view: &mut CellixView| {
            let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, vec2(8., 18.)));
            out.textures_delta.clear();
        };
        let typed = |view: &mut CellixView, text: &str| {
            view.events(
                &[egui::Event::Text(text.into())],
                true,
                true,
                (false, egui::Modifiers::NONE),
            );
        };
        let said = |server: &UnixStream, wait: Duration| {
            server.set_read_timeout(Some(wait)).unwrap();
            let mut words = Vec::new();
            while let Ok(cellix_wire::Incoming::Msg(bytes)) = cellix_wire::read(&mut &*server) {
                words.push(cellix_wire::decode::<ClientMsg>(&bytes).unwrap());
                server
                    .set_read_timeout(Some(Duration::from_millis(50)))
                    .unwrap();
            }
            words
        };
        // What went with each letter typed: how long the dialog had stood, in words.
        let stood = |words: Vec<ClientMsg>| -> Vec<String> {
            let mut out = Vec::new();
            let mut seen = None;
            for word in words {
                match word {
                    ClientMsg::Seen { dialog, ms } => seen = Some((dialog, ms)),
                    ClientMsg::Input(cellix_wire::Input::Text(text)) => {
                        out.push(match seen.take() {
                            Some((7, ms)) if ms >= 300 => format!("{text} after 300 ms"),
                            Some((7, _)) => format!("{text} too soon"),
                            Some((other, _)) => format!("{text} of dialog {other}"),
                            None => format!("{text} unseen"),
                        });
                    }
                    _ => {}
                }
            }
            out
        };
        let dialog = |seq| {
            // Any picture: the frame's dialog placement is what the view times.
            let mut frame = fake::frame(&fake::grid("code"), seq);
            if let ServerMsg::Frame(frame) = &mut frame {
                frame.dialog = Some(7);
            }
            frame
        };
        // Painted at its size with no dialog, then behind.
        server
            .write_all(&fake::bytes(&[
                fake::welcome(&"a".repeat(32)),
                fake::frame(&fake::grid("code"), 1),
            ]))
            .unwrap();
        fake::until(&mut view, &ctx, |v, _| !v.stale() && v.mirror.seq() == 1);
        paint(&mut view);
        view.poll(&ctx);
        view.poll(&ctx);
        // The dialog taken in behind, and behind for 350 ms.
        server.write_all(&fake::bytes(&[dialog(2)])).unwrap();
        fake::until(&mut view, &ctx, |v, _| v.mirror.seq() == 2);
        std::thread::sleep(Duration::from_millis(350));
        view.poll(&ctx);
        said(&server, Duration::from_millis(200));
        // Painted, and n typed in the next update.
        paint(&mut view);
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "n");
        assert_eq!(stood(said(&server, Duration::from_secs(5))), ["n too soon"]);
        // On the screen, painted every update, for 350 ms.
        let on = Instant::now();
        while on.elapsed() < Duration::from_millis(350) {
            view.poll(&ctx);
            paint(&mut view);
            std::thread::sleep(Duration::from_millis(20));
        }
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "y");
        assert_eq!(
            stood(said(&server, Duration::from_secs(5))),
            ["y after 300 ms"]
        );
        // Behind for 350 ms, then back: the update it's back in drops its input, and the next
        // counts from the paint it came back in.
        let behind = Instant::now();
        while behind.elapsed() < Duration::from_millis(350) {
            view.poll(&ctx);
            std::thread::sleep(Duration::from_millis(20));
        }
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "x");
        view.poll(&ctx);
        paint(&mut view);
        typed(&mut view, "z");
        assert_eq!(stood(said(&server, Duration::from_secs(5))), ["z too soon"]);
    }
}

/// What tests drive a view with: a child that plays a server's words.
#[cfg(all(test, unix))]
pub(crate) mod fake {
    use super::*;
    use cellix_wire::{Incoming, ledger};
    use std::path::Path;

    /// A fixture grid of `grid_paint`'s.
    pub fn grid(name: &str) -> Grid {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/grid_paint")
            .join(format!("{name}.grid"));
        let bytes = std::fs::read(path).unwrap();
        let parts = cellix_wire::decode(&cellix_wire::inflate(&bytes).unwrap()).unwrap();
        Grid::from_parts(parts)
    }

    /// The server's yes, as `runtime`.
    pub fn welcome(runtime: &str) -> ServerMsg {
        welcome_at(runtime, cellix_wire::MINOR)
    }

    /// The same, from a server of wire `minor`.
    pub fn welcome_at(runtime: &str, minor: u16) -> ServerMsg {
        ServerMsg::Welcome(Welcome {
            major: cellix_wire::MAJOR,
            minor,
            version: "0.38.0".into(),
            runtime: runtime.into(),
            view: 1,
            folder: "/work".into(),
        })
    }

    /// A whole frame of `grid`, from a blank one.
    pub fn frame(grid: &Grid, seq: u64) -> ServerMsg {
        let blank = cellix_wire::grid::blank((grid.width(), grid.height()));
        let mut sent = ledger::Sent::new(Reach::Local);
        let (mut frame, _) = cellix_wire::grid::encode(&blank, grid, None, &mut sent);
        frame.seq = seq;
        frame.base = 0;
        ServerMsg::Frame(frame)
    }

    /// Messages as a server writes them.
    pub fn bytes(msgs: &[ServerMsg]) -> Vec<u8> {
        let mut out = Vec::new();
        for msg in msgs {
            cellix_wire::write(&mut out, msg, false).unwrap();
        }
        out
    }

    /// What a client wrote, as messages.
    pub fn heard(bytes: &[u8]) -> Vec<ClientMsg> {
        let mut rest = bytes;
        let mut out = Vec::new();
        while let Ok(Incoming::Msg(payload)) = cellix_wire::read(&mut rest) {
            out.push(cellix_wire::decode(&payload).unwrap());
        }
        out
    }

    /// Polls `view` until `done` says so, for ten seconds at most.
    pub fn until(
        view: &mut CellixView,
        ctx: &Context,
        mut done: impl FnMut(&CellixView, &[Heard]) -> bool,
    ) -> Vec<Heard> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut all = Vec::new();
        loop {
            all.extend(view.poll(ctx));
            if done(view, &all) {
                return all;
            }
            assert!(
                Instant::now() < deadline,
                "the view never got there: {all:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The machine Desktop runs on, as the other windows on the workspace name it (#108): what
/// `CELLIX_MACHINE` says, else the host's name up to its first dot, as the CLI's is.
fn machine_name() -> String {
    // Only a label, never a path or an account, whatever the setting says.
    if let Some(named) = std::env::var("CELLIX_MACHINE")
        .ok()
        .and_then(|n| cellix_wire::machine_label(&n))
    {
        return named;
    }
    #[cfg(unix)]
    {
        let mut buffer = [0u8; 256];
        // SAFETY: the buffer is as long as it says, and the name is cut at its first zero.
        let ok = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0;
        if ok {
            let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
            let name = String::from_utf8_lossy(&buffer[..end]);
            if let Some(short) = name.split('.').next().and_then(cellix_wire::machine_label) {
                return short;
            }
        }
    }
    #[cfg(windows)]
    if let Some(named) = std::env::var("COMPUTERNAME")
        .ok()
        .and_then(|n| cellix_wire::machine_label(&n))
    {
        return named;
    }
    if cfg!(target_os = "macos") {
        "this Mac".to_string()
    } else {
        "this machine".to_string()
    }
}

/// A new window's id, kept through its reconnects.
fn window_id() -> u64 {
    let mut random = [0u8; 8];
    if getrandom::fill(&mut random).is_err() {
        use std::hash::{BuildHasher, Hasher};
        let mut hash = std::collections::hash_map::RandomState::new().build_hasher();
        hash.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        return hash.finish();
    }
    u64::from_le_bytes(random)
}

/// What's said once a copy of a remote file is open: that it's a copy, and read-only, since
/// what's changed in it never goes back to the server.
fn copy_notice(path: &std::path::Path, shown: bool) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let did = if shown { "Showing" } else { "Opened" };
    format!("{did} a read-only copy of {name}: changes made to it don't go back to the server")
}
