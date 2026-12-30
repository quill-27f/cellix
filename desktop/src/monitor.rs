//! Desktop's Machine page (#381): how busy the machine Desktop runs on is, and whose work it
//! is. The sums and words are the terminal page's own (`cellix_components::machine_page`).
//!
//! The reading is Cellix's: `cellix --desktop-sessions machine`, run by the CLI Desktop runs elsewhere, one
//! line each two seconds. It runs only while the page is up and ends as its stdin closes.

use super::*;
use cellix_components::machine::{Busy, FORM, busy_of, version_of};
use cellix_components::machine_page::{self as model, Act, Key as Row, Page as Readings};
use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::io::{BufRead, Read as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// With no line for this long, the reading is not coming.
const QUIET: Duration = Duration::from_secs(6);
/// No line of a reading is near this long.
const LONGEST: u64 = 4 << 20;
/// A reader told to end that hasn't by then is ended.
const GRACE: Duration = Duration::from_secs(5);
const ROW: f32 = 28.;
/// The height of the line over the picture.
const HEAD: f32 = 30.;
/// The air between an area's edges and the parts in it.
const INSET: f32 = 8.;
/// The air between one area's edge and the next's.
const AREA_GAP: f32 = 4.;
const NARROW: f32 = 720.;

/// The reader process, one to a window, ended when dropped.
struct Reader {
    /// Closing it is how the reader is told to end.
    stdin: Option<ChildStdin>,
    child: Option<Child>,
    /// A scene's: a line has been taken.
    #[cfg(all(feature = "visual", unix))]
    said: bool,
    /// Each with when it came, whenever it's taken.
    lines: Receiver<(Instant, Result<Busy, String>)>,
    heard: Instant,
}

impl Reader {
    fn start(cli: &std::path::Path, ctx: &Context) -> Result<Self, String> {
        let mut command = Command::new(cli);
        command
            // An older Cellix refuses the word and does nothing.
            .args(["--desktop-sessions", "machine"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window of its own.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("Cellix couldn't be started: {error}"))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tell, lines) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let read = move || {
            let Some(stdout) = stdout else {
                return;
            };
            let mut from = std::io::BufReader::new(stdout);
            let mut versioned = false;
            let why = loop {
                let mut line = String::new();
                match (&mut from).take(LONGEST).read_line(&mut line) {
                    Ok(_) if line.ends_with('\n') => {}
                    // Ended, or in the middle of a line.
                    _ => break ended(stderr, versioned),
                }
                if !versioned {
                    match version_of(&line) {
                        Some(FORM) => versioned = true,
                        Some(other) => {
                            break format!(
                                "Its Cellix answers in form {other}, and this Desktop reads \
                                 form {FORM}. Update both."
                            );
                        }
                        None => break "Its Cellix sent what can't be read.".to_string(),
                    }
                    continue;
                }
                let Some(busy) = busy_of(&line) else {
                    break "Its Cellix sent what can't be read.".to_string();
                };
                if tell.send((Instant::now(), Ok(busy))).is_err() {
                    return;
                }
                ctx.request_repaint();
            };
            let _ = tell.send((Instant::now(), Err(why)));
            ctx.request_repaint();
        };
        let reader = Self {
            stdin,
            child: Some(child),
            lines,
            heard: Instant::now(),
            #[cfg(all(feature = "visual", unix))]
            said: false,
        };
        std::thread::Builder::new()
            .name("machine-read".into())
            .spawn(read)
            .map_err(|error| format!("The reading couldn't be followed: {error}"))?;
        Ok(reader)
    }
}

/// Why a reader that ended did, from what it said on its way out.
fn ended(stderr: Option<std::process::ChildStderr>, versioned: bool) -> String {
    let mut said = String::new();
    if let Some(stderr) = stderr {
        let _ = stderr.take(4096).read_to_string(&mut said);
    }
    let said = said.lines().find(|line| !line.trim().is_empty());
    match (versioned, said) {
        (_, Some(said)) => format!("The reading ended: {}", said.trim()),
        (true, None) => "The reading ended.".to_string(),
        (false, None) => "Its Cellix may be too old to read it.".to_string(),
    }
}

impl Drop for Reader {
    /// Tells it to end and collects it, off the drawing thread.
    fn drop(&mut self) {
        drop(self.stdin.take());
        let Some(child) = self.child.take() else {
            return;
        };
        let (give, take) = std::sync::mpsc::channel::<Child>();
        let thread = std::thread::Builder::new().name("machine-end".into());
        let waits = move || {
            if let Ok(child) = take.recv() {
                collect(child, GRACE);
            }
        };
        match thread.spawn(waits) {
            Ok(_) => {
                if let Err(back) = give.send(child) {
                    collect(back.0, Duration::ZERO);
                }
            }
            // With no thread to wait on it, it's ended and collected here.
            Err(_) => collect(child, Duration::ZERO),
        }
    }
}

/// Waits `grace` for a reader told to end, ends it past that, and collects it.
fn collect(mut child: Child, grace: Duration) {
    let asked = Instant::now();
    while asked.elapsed() < grace {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Ours, started above, and it didn't go when told.
    let _ = child.kill();
    let _ = child.wait();
}

/// What a scene's picture of the page waits for.
#[cfg(all(any(test, feature = "visual"), unix))]
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Awaits {
    #[default]
    Nothing,
    /// The sidebar's sign, which comes from the workspace's server, in its own time.
    Sign,
    /// A workspace standing in its box, by an ID that's asked for on a thread of its own.
    InItsBox,
}

/// What a window keeps of its Machine page.
#[derive(Default)]
pub(super) struct Monitor {
    readings: Readings,
    reader: Option<Reader>,
    /// The IDs of the Vitrine machines asked about, for as long as the page is up.
    ids: crate::away::Ids,
    /// Why there is no reading, until Try Again or the page is opened anew.
    failed: Option<String>,
    /// Whether the pointer was on the list at the last frame, where rows mustn't move.
    over_list: bool,
    /// The row the keys went to, to be scrolled into view.
    reveal: Option<usize>,
    /// A scene's: the frames drawn since the reader's first line.
    #[cfg(all(feature = "visual", unix))]
    frames: u32,
    /// A scene's: what its picture waits for beside the reader's first line.
    #[cfg(all(any(test, feature = "visual"), unix))]
    pub(super) awaits: Awaits,
    /// A scene's: the page is scrolled to its end.
    #[cfg(all(feature = "visual", unix))]
    pub(super) to_end: bool,
}

impl Monitor {
    /// Ten made-up minutes behind a scene's first reading, for its graphs.
    #[cfg(all(feature = "visual", unix))]
    pub(super) fn made_up_past(&mut self) {
        const GIB: u64 = 1024 * 1024 * 1024;
        for n in (1..60u64).rev() {
            let Some(at) = Instant::now().checked_sub(Duration::from_secs(10 * n)) else {
                continue;
            };
            let share = (60 - n) as f64 / 60.;
            let mut busy = Busy::default();
            busy.machine.cores = 10;
            busy.machine.cpu = Some(2. + 4. * share + (n % 7) as f64 / 5.);
            busy.machine.memory_total = Some(32 * GIB);
            busy.machine.memory_free = Some(GIB * 15 - (share * 10.5 * GIB as f64) as u64);
            self.readings.take(busy, false, at);
        }
    }

    /// Keeps a reader while the page is `up`, and takes what it has read. Shut, nothing is
    /// kept: what's read next is read anew.
    fn poll(&mut self, up: bool, cli: impl FnOnce() -> std::path::PathBuf, ctx: &Context) {
        if !up {
            if self.reader.is_some() || self.failed.is_some() || self.readings.busy().is_some() {
                *self = Self::default();
            }
            return;
        }
        if self.failed.is_some() {
            return;
        }
        let reader = match &mut self.reader {
            Some(reader) => reader,
            none => match Reader::start(&cli(), ctx) {
                Ok(reader) => none.insert(reader),
                Err(why) => return self.fail(why),
            },
        };
        let mut why = None;
        loop {
            match reader.lines.try_recv() {
                Ok((at, Ok(busy))) => {
                    reader.heard = at;
                    #[cfg(all(feature = "visual", unix))]
                    {
                        reader.said = true;
                    }
                    self.readings.take(busy, self.over_list, at);
                }
                Ok((_, Err(ended))) => why = Some(ended),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    why.get_or_insert_with(|| "The reading ended.".to_string());
                    break;
                }
            }
        }
        if why.is_none() && reader.heard.elapsed() >= QUIET {
            why = Some("Nothing has been read for 6 seconds.".to_string());
        }
        match why {
            Some(why) => self.fail(why),
            None => ctx.request_repaint_after(Duration::from_secs(1)),
        }
    }

    /// Shows why, and none of the numbers read before: they'd pass for new ones.
    fn fail(&mut self, why: String) {
        let failed = Self {
            failed: Some(why),
            ..Self::default()
        };
        // A scene still waits for what it pictures: the error page isn't it.
        #[cfg(all(any(test, feature = "visual"), unix))]
        let failed = Self {
            awaits: self.awaits,
            ..failed
        };
        *self = failed;
    }

    /// Whether a scene's picture can't come any more: it shows what a reading says.
    #[cfg(all(any(test, feature = "visual"), unix))]
    fn lost(&self) -> bool {
        self.failed.is_some() && self.awaits != Awaits::Nothing
    }
}

/// A path as the reading gives it can have had bytes replaced: such a one names nothing.
fn whole(path: &std::path::Path) -> Option<&str> {
    path.to_str().filter(|path| !path.contains('\u{fffd}'))
}

/// What the agent in the session held at `socket` goes by (`program::SESSION` in Cellix).
fn session_of(socket: &std::path::Path) -> Option<String> {
    let stem = whole(socket).and_then(|_| socket.file_stem())?.to_str()?;
    Some(format!("program:{stem}"))
}

impl Desktop {
    /// Each frame: a reader while the Machine page is up, and none otherwise.
    pub(super) fn read_machine(&mut self, ctx: &Context) {
        let up = self.page == Page::Machine;
        self.monitor.poll(up, local_cli, ctx);
    }

    /// Brings forward the workspace in `folder` and in it the tab of the session at `socket`,
    /// opening the workspace here where it isn't.
    fn go_to_session(&mut self, folder: &std::path::Path, socket: &std::path::Path) {
        let (Some(folder), Some(session)) = (whole(folder), session_of(socket)) else {
            return;
        };
        let real = |path: &str| std::fs::canonicalize(path).ok();
        let there = real(folder);
        let open = self.tabs.iter().position(|tab| {
            tab.entry.kind == Kind::Local
                && (tab.entry.directory == folder
                    || there.is_some() && real(&tab.entry.directory) == there)
        });
        match open {
            Some(at) => self.select(at),
            None => {
                let name = std::path::Path::new(folder).file_name();
                self.open_folder(Bookmark {
                    kind: Kind::Local,
                    name: name.map_or_else(|| folder.into(), |n| n.to_string_lossy().into()),
                    space: self.space.clone(),
                    directory: folder.into(),
                    ..Default::default()
                });
                if self.page != Page::Session {
                    return;
                }
            }
        }
        if let Some(tab) = self.tabs.get_mut(self.current) {
            tab.in_shell = false;
            tab.client.look_at(session);
        }
    }

    /// Brings forward the open workspace that the page knows by `key`.
    fn go_to_away(&mut self, key: &str) {
        let mut tabs = self.tabs.iter();
        let at = tabs.position(|tab| crate::away::key(&tab.entry) == key);
        if let Some(at) = at {
            self.select(at);
        }
    }

    pub(super) fn machine_page(&mut self, ui: &mut Ui) {
        let keys = ui.input_mut(|input| {
            [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::Enter]
                .map(|key| input.consume_key(Modifiers::NONE, key))
        });
        let mut act = None;
        match keys {
            [true, ..] => self.monitor.reveal = self.monitor.readings.step(1),
            [_, true, _] => self.monitor.reveal = self.monitor.readings.step(-1),
            [_, _, true] => act = self.monitor.readings.entered(),
            _ => {}
        }
        // The workspaces open here that run elsewhere: no reading of this machine has them.
        if let Some(busy) = self.monitor.readings.busy() {
            let open = self.tabs.iter().map(|tab| crate::away::Open {
                entry: &tab.entry,
                machine: self.library.machine_label(&tab.entry),
                linked: !tab.disconnected && tab.client.live(),
                folder: tab.client.connected_folder(),
            });
            let ctx = ui.ctx().clone();
            let wake = move || ctx.request_repaint();
            let ids = &mut self.monitor.ids;
            let away = crate::away::away(open, busy, ids, crate::away::ask, wake);
            let held = self.monitor.over_list;
            self.monitor.readings.open_elsewhere(away, held);
        }
        let mut again = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::NONE.inner_margin(24).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(12., 14.);
                    if let Some(why) = &self.monitor.failed {
                        ui.heading("Machine");
                        ui.label(format!("{}. {why}", model::UNREAD));
                        again = ui.button("Try Again").clicked();
                    } else {
                        // Drawn whatever a key asked for.
                        let pressed = draw(ui, &mut self.monitor);
                        act = act.take().or(pressed);
                    }
                });
            });
        // The scene's picture, some frames after the reader's first line, which comes after
        // the second frame's picture the other scenes take.
        #[cfg(all(feature = "visual", unix))]
        if std::env::var_os("CELLIX_SCENE_CAPTURE").is_some() {
            let read = self
                .monitor
                .reader
                .as_ref()
                .is_some_and(|reader| reader.said);
            if self.monitor.lost() {
                eprintln!(
                    "no picture: {}",
                    self.monitor.failed.as_deref().unwrap_or("")
                );
                std::process::exit(1);
            }
            if read || self.monitor.failed.is_some() {
                self.monitor.frames += 1;
                let come = match self.monitor.awaits {
                    Awaits::Nothing => true,
                    Awaits::Sign => {
                        (self.tabs.iter()).any(|tab| tab.client.memory_short().is_some())
                    }
                    Awaits::InItsBox => ui
                        .ctx()
                        .data(|data| data.get_temp(egui::Id::unique(BOXED_IN_VIEW)) == Some(true)),
                };
                if self.monitor.frames > 20 && come {
                    crate::visual::capture(ui.ctx(), "Machine");
                }
                ui.ctx().request_repaint();
            }
        }
        if again {
            self.monitor = Monitor::default();
            ui.ctx().request_repaint();
        }
        match act {
            Some(Act::Pick(row)) => self.monitor.readings.press(row),
            Some(Act::GoTo(folder, socket)) => self.go_to_session(&folder, &socket),
            Some(Act::Open(key)) => self.go_to_away(&key),
            // Desktop's reader takes no orders, so no job it lists says it can be stopped.
            Some(Act::AskStop(_)) | None => {}
        }
    }
}

fn draw(ui: &mut Ui, monitor: &mut Monitor) -> Option<Act> {
    let narrow = ui.available_width() < NARROW;
    let weak = ui.visuals().weak_text_color();
    let amber = crate::alerts::approval_colour(ui);
    let Some(busy) = monitor.readings.busy().cloned() else {
        ui.heading("Machine");
        ui.colored_label(weak, model::LOOKING);
        return None;
    };
    let mut act = None;
    let here = if ui.ctx().os().is_mac() {
        "This Mac"
    } else {
        "This computer"
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(heavy("Machine").heading());
        ui.colored_label(weak, model::what(&busy, here, narrow));
    });
    let headline = model::headline(&busy, narrow);
    // One line of one height whatever it says, so the rows under it stay where they are. Words
    // too long for it are cut, and said whole under the pointer.
    let line = vec2(ui.available_width(), HEAD);
    let across = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(line, across, |ui| {
        ui.set_min_size(line);
        if let Some((name, folder, socket)) = &headline.holder
            && whole(folder).is_some()
            && ui
                .push_id(("monitor-head", folder, socket), |ui| {
                    ui.button(format!("Go to {name}"))
                })
                .inner
                .clicked()
        {
            act = Some(Act::GoTo(folder.clone(), socket.clone()));
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let said = heavy(&headline.said).strong().size(16.);
            let said = if busy.machine.short {
                said.color(amber)
            } else {
                said
            };
            ui.add(egui::Label::new(said).truncate());
            // Cut off, the sentence would lose what matters, so the short form stands in.
            let body = egui::TextStyle::Body.resolve(ui.style()).size;
            if let Some(most) = &headline.most {
                let most = match &headline.most_short {
                    Some(short) if width(ui, most, body) > ui.available_width() => short,
                    _ => most,
                };
                let most = egui::RichText::new(most).color(weak);
                ui.add(egui::Label::new(most).truncate());
            }
        });
    });
    if let Some(detail) = model::ram_detail(&busy, narrow) {
        ui.add(egui::Label::new(egui::RichText::new(detail).color(weak)).truncate());
    }
    let line = vec2(ui.available_width(), ROW);
    ui.allocate_ui_with_layout(line, across, |ui| {
        ui.set_min_size(line);
        let by_cpu = monitor.readings.by_cpu;
        for (name, cpu) in [("CPU", true), ("Memory", false)] {
            // Both halves are outlined: an unpicked one with none reads as a label.
            let half = egui::Button::new(name)
                .selected(by_cpu == cpu)
                .frame_when_inactive(true);
            if ui.add(half).clicked() {
                monitor.readings.order_by(cpu);
            }
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.colored_label(weak, model::picture_title(by_cpu));
            // Beside the heading, where it moves nothing.
            if let Some(said) = model::over(&busy, narrow).filter(|_| !by_cpu) {
                ui.add(egui::Label::new(egui::RichText::new(said).color(weak)).truncate());
            }
        });
    });
    if let Some(row) = picture(ui, &monitor.readings, &busy, narrow) {
        act = Some(Act::Pick(row));
    }
    figures(ui, &monitor.readings, &busy, narrow);
    let reveal = monitor.reveal.take();
    // Its line is kept when there's nothing to say, so the rows under it stay where they are.
    let lacks = busy.gap;
    let said = if lacks { model::INCOMPLETE } else { " " };
    ui.add(egui::Label::new(egui::RichText::new(said).color(weak)).truncate());
    let list = ui.scope(|ui| list(ui, &monitor.readings, &busy, reveal));
    #[cfg(all(feature = "visual", unix))]
    if monitor.to_end {
        ui.scroll_to_rect(list.response.rect, Some(egui::Align::BOTTOM));
    }
    monitor.over_list = ui.rect_contains_pointer(list.response.rect);
    act.or(list.inner)
}

fn words(ui: &Ui, clip: Rect, at: Pos2, align: Align2, text: &str, size: f32, ink: egui::Color32) {
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(at, align, text, FontId::proportional(size), ink);
}

/// How wide `text` stands.
fn width(ui: &Ui, text: &str, size: f32) -> f32 {
    let font = FontId::proportional(size);
    let painter = ui.painter();
    painter
        .layout_no_wrap(text.to_string(), font, egui::Color32::WHITE)
        .size()
        .x
}

/// The weight of the headline and of the names a level up: workspaces over their sessions.
const HEAVY: f32 = 600.;

fn heavy(said: &str) -> egui::RichText {
    egui::RichText::new(said).variation(b"wght", HEAVY)
}

/// `words`, heavier.
fn name(ui: &Ui, clip: Rect, at: Pos2, text: &str, size: f32, ink: egui::Color32) {
    let format = egui::TextFormat {
        font_id: FontId::proportional(size),
        color: ink,
        coords: egui::epaint::text::VariationCoords::new([(b"wght", HEAVY)]),
        ..Default::default()
    };
    let job = egui::text::LayoutJob::single_section(text.to_string(), format);
    let painter = ui.painter().with_clip_rect(clip);
    let galley = painter.layout_job(job);
    painter.galley(at, galley, ink);
}

/// What a row is, as the terminal marks it: an agent, what it runs, or the rest.
fn mark(ui: &Ui, center: Pos2, icon: cellix_render::Icon, ink: egui::Color32) {
    let p = ui.painter();
    let stroke = Stroke::new(1.3, ink);
    let at = |x, y| center + vec2(x, y);
    let line = |points: &[(f32, f32)]| {
        let points = points.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(egui::Shape::line(points, stroke));
    };
    match icon {
        cellix_render::Icon::Agents => {
            let head = Rect::from_min_max(at(-6., -2.), at(6., 6.));
            p.rect_stroke(head, 2., stroke, StrokeKind::Middle);
            line(&[(0., -2.), (0., -6.)]);
            for x in [-2.5, 2.5] {
                p.circle_filled(at(x, 2.), 1.1, ink);
            }
        }
        cellix_render::Icon::Terminal => {
            line(&[(-6., -4.), (-2., 0.), (-6., 4.)]);
            line(&[(0., 4.), (6., 4.)]);
        }
        cellix_render::Icon::Globe => {
            p.circle_stroke(center, 5., stroke);
            line(&[(-5., 0.), (5., 0.)]);
        }
        cellix_render::Icon::More => {
            for x in [-4.5, 0., 4.5] {
                p.circle_filled(at(x, 0.), 1.3, ink);
            }
        }
        _ => {}
    }
}

/// A rounded area's edge in dashes, for what is nobody's.
fn dashed(ui: &Ui, block: Rect, stroke: Stroke) {
    let r = block.shrink(0.5);
    let points = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    let dashes = egui::Shape::dashed_line(&points, stroke, 4., 3.);
    ui.painter().extend(dashes);
}

/// Whether the row of a workspace standing in its box was drawn in view, for its scene.
#[cfg(all(feature = "visual", unix))]
const BOXED_IN_VIEW: &str = "monitor-boxed-in-view";

/// The areas side by side, each as wide as its share; gives the row a press on one picks.
fn picture(ui: &mut Ui, page: &Readings, busy: &Busy, narrow: bool) -> Option<Row> {
    let Some((whole, areas)) = model::areas(page, busy) else {
        ui.label("Not known yet");
        return None;
    };
    let size = vec2(ui.available_width(), if narrow { 96. } else { 148. });
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let visuals = ui.visuals();
    let (text, weak) = (visuals.text_color(), visuals.weak_text_color());
    let line = visuals.widgets.noninteractive.bg_stroke;
    // Workspaces stand off the ground, and what's in them off them.
    // In the light theme a control's fill is white, which hardly shows on the ground there.
    let fill = if visuals.dark_mode {
        visuals.widgets.inactive.weak_bg_fill
    } else {
        visuals.panel_fill.lerp_to_gamma(text, 0.08)
    };
    let raised = fill.lerp_to_gamma(text, 0.08);
    let amber = crate::alerts::approval_colour(ui);
    const GAP: f32 = 2.;
    let cores = busy.machine.cores;
    let areas = folded(ui, whole, areas, rect.width(), (page.by_cpu, cores));
    let shares = model::shares(whole, &areas);
    let across = rect.width() - AREA_GAP * areas.len().saturating_sub(1) as f32;
    // Each as wide as its share and no wider, so none is wider than one that holds more.
    let wides: Vec<f32> = shares.iter().map(|share| across * *share as f32).collect();
    let mut at = rect.left();
    let mut pressed = None;
    for (area, wide) in areas.iter().zip(wides) {
        let wide = wide.max(0.);
        let block = Rect::from_min_size(pos2(at, rect.top()), vec2(wide, rect.height()));
        at += wide + AREA_GAP;
        let response = ui.interact(
            block,
            egui::Id::unique(("monitor-area", &area.name, format!("{:?}", area.key))),
            Sense::click(),
        );
        let response = response.on_hover_text(format!("{} · {}", area.name, area.said));
        if response.clicked() {
            pressed = area.key.clone().or(pressed);
        }
        let chosen = area.key.is_some() && area.key == page.picked;
        let border = if chosen {
            Stroke::new(1.5, crate::chrome::accent(ui))
        } else if response.hovered() {
            Stroke::new(1., text)
        } else {
            line
        };
        if area.look == model::Look::Workspace {
            ui.painter().rect_filled(block, 4., fill);
        }
        let nobodys = matches!(area.look, model::Look::Free | model::Look::Unknown);
        if nobodys && !chosen && !response.hovered() {
            dashed(ui, block, Stroke::new(1., weak.gamma_multiply(0.7)));
        } else if area.look != model::Look::Workspace || chosen || response.hovered() {
            ui.painter()
                .rect_stroke(block, 4., border, StrokeKind::Inside);
        }
        let room = block.shrink(9.);
        // Whole or not at all: where they don't fit, the pointer and the list say them.
        // "Everything else" keeps its name: on two lines where one has no room for it.
        let long = width(ui, &area.name, 13.) > room.width();
        let (name, more) = match area.name.split_once(' ') {
            Some((first, rest)) if long && area.look == model::Look::Else => (first, Some(rest)),
            _ => (area.name.as_str(), None),
        };
        let fits = |words: &str| width(ui, words, 12.) <= room.width();
        let named = width(ui, name, 13.) <= room.width();
        // Two lines for the figure where no parts stand under it.
        let figure = model::figure_rows(&area.said, area.parts.is_empty(), fits);
        let boxed = format!("{} · Linux box", area.said);
        let figure = match area.look {
            model::Look::Box if fits(&boxed) => vec![boxed.as_str()],
            _ => figure,
        };
        let ink = if matches!(area.look, model::Look::Workspace | model::Look::Box) {
            text
        } else {
            weak
        };
        let mut down = 0.;
        if named {
            if area.look == model::Look::Workspace {
                self::name(ui, block, room.min, name, 13., ink);
            } else {
                words(ui, block, room.min, Align2::LEFT_TOP, name, 13., ink);
            }
            down = 20.;
            if let Some(more) = more {
                let under = room.min + vec2(0., 18.);
                words(ui, block, under, Align2::LEFT_TOP, more, 13., ink);
                down = 38.;
            }
        }
        for said in figure {
            let under = room.min + vec2(0., down);
            words(ui, block, under, Align2::LEFT_TOP, said, 12., weak);
            down += 16.;
        }
        let total: f64 = area.parts.iter().map(|p| p.value).sum();
        if total <= 0. || wide < 32. {
            continue;
        }
        let tall = if narrow { 32. } else { 62. };
        let foot = Rect::from_min_max(
            pos2(block.left() + INSET, block.bottom() - INSET - tall),
            block.right_bottom() - vec2(INSET, INSET),
        );
        // The name, and the size where it's said, with the air inside a piece.
        let needs = |ui: &Ui, part: &model::Part| {
            let note = match narrow || part.hot {
                true => 0.,
                false => width(ui, &part.note, 12.),
            };
            (width(ui, &part.name, 12.).max(note) + 16.).ceil()
        };
        let rough = foot.width() - GAP * area.parts.len().saturating_sub(1) as f32;
        let shows =
            |part: &model::Part| rough * (part.value / area.value) as f32 >= needs(ui, part);
        let holds_name = |part: &model::Part| needs(ui, part) <= foot.width();
        let parts = model::drawn_parts(&area.parts, holds_name, shows, (page.by_cpu, cores));
        let across = foot.width() - GAP * parts.len().saturating_sub(1) as f32;
        let wides = model::part_widths(&parts, area.value, across, |part| needs(ui, part));
        // An area with no room for a word of any piece shows none: the list has them.
        let says = |(part, wide): (&model::Part, &f32)| {
            let fits = |words: &str| width(ui, words, 12.) <= *wide - 16.;
            fits(&part.name) || !model::figure_rows(figure_of(part), !narrow, fits).is_empty()
        };
        if !parts.iter().zip(&wides).any(says) {
            continue;
        }
        let mut x = foot.left();
        for (part, wide) in parts.iter().zip(wides) {
            let wide = wide.max(0.);
            let piece = Rect::from_min_size(pos2(x, foot.top()), vec2(wide, foot.height()));
            x += wide + GAP;
            let back = if part.hot {
                amber.gamma_multiply(0.24)
            } else {
                raised
            };
            ui.painter().rect_filled(piece, 4., back);
            if part.hot {
                let edge = Stroke::new(1., amber);
                ui.painter()
                    .rect_stroke(piece, 4., edge, StrokeKind::Inside);
            }
            let room = piece.shrink(8.);
            let fits = |words: &str| width(ui, words, 12.) <= room.width();
            if !part.name.is_empty() && fits(&part.name) {
                words(ui, piece, room.min, Align2::LEFT_TOP, &part.name, 12., text);
                let note = [part.note.as_str(), figure_of(part)]
                    .into_iter()
                    .find(|note| fits(note));
                if let Some(note) = note.filter(|_| !narrow) {
                    let under = room.min + vec2(0., 18.);
                    words(ui, piece, under, Align2::LEFT_TOP, note, 12., weak);
                }
            } else {
                // Narrow, a part has one line only.
                let figure = model::figure_rows(figure_of(part), !narrow, fits);
                for (row, said) in figure.into_iter().enumerate() {
                    let under = room.min + vec2(0., 16. * row as f32);
                    words(ui, piece, under, Align2::LEFT_TOP, said, 12., weak);
                }
                if !part.name.is_empty() {
                    let id = egui::Id::unique(("monitor-part", &area.name, &part.name));
                    ui.interact(piece, id, Sense::hover())
                        .on_hover_text(format!("{} · {}", part.name, figure_of(part)));
                }
            }
        }
    }
    pressed
}

/// A part's size alone, without whose it is.
fn figure_of(part: &model::Part) -> &str {
    part.note.rsplit(" · ").next().unwrap_or_default()
}

/// The workspaces' and boxes' areas, the largest first, with those too narrow to say their
/// name and size in one; what isn't one of them stays as it is, after them.
fn folded(
    ui: &Ui,
    whole: f64,
    areas: Vec<model::Area>,
    total: f32,
    (by_cpu, cores): (bool, u32),
) -> Vec<model::Area> {
    let shares = model::shares(whole, &areas);
    let across = total - AREA_GAP * areas.len().saturating_sub(1) as f32;
    // Each area that isn't free has the same width for the same size.
    let each = (areas.iter().zip(&shares))
        .find(|(area, _)| area.look != model::Look::Free && area.value > 0.0)
        .map_or(0.0, |(area, share)| share / area.value);
    let held = |area: &model::Area| matches!(area.look, model::Look::Workspace | model::Look::Box);
    let (held, rest): (Vec<_>, Vec<_>) = areas.into_iter().partition(held);
    let fits = |area: &model::Area| {
        let room = across * (area.value * each) as f32 - 18.;
        width(ui, &area.name, 13.) <= room && width(ui, &area.said, 12.) <= room
    };
    let mut areas = model::fold(
        held,
        |area| area.value,
        fits,
        |small| model::more_areas(small, by_cpu, cores),
    );
    areas.extend(rest);
    areas
}

/// The machine's totals, with the last ten minutes of CPU and memory as small bars.
fn figures(ui: &mut Ui, page: &Readings, busy: &Busy, narrow: bool) {
    let weak = ui.visuals().weak_text_color();
    ui.horizontal_wrapped(|ui| {
        let mut said = model::figures(page, busy, narrow);
        let gap = ui.spacing().item_spacing.x;
        let needs = |ui: &Ui, (name, value, graph): &(&str, String, Option<bool>)| {
            let bars = if graph.is_some() { 96. + gap } else { 0. };
            width(ui, name, 13.) + width(ui, value, 13.) + gap + bars
        };
        // Load is the first to go: one figure alone on a second row reads as something else.
        let whole: f32 = said.iter().map(|f| needs(ui, f) + 12. + 2. * gap).sum();
        if whole - 12. - 2. * gap > ui.available_width() {
            said.retain(|(name, ..)| *name != "Load");
        }
        for figure in said {
            let needs = needs(ui, &figure);
            let (name, value, graph) = figure;
            // A figure goes to the next row whole, never its name without its number.
            if ui.cursor().left() > ui.max_rect().left()
                && ui.available_size_before_wrap().x < needs
            {
                ui.end_row();
            }
            ui.colored_label(weak, name);
            if !value.is_empty() {
                ui.label(value);
            }
            if let Some(of_cpu) = graph {
                spark(ui, page, of_cpu);
            }
            ui.add_space(12.);
        }
    });
}

fn spark(ui: &mut Ui, page: &Readings, of_cpu: bool) {
    const BARS: u32 = 24;
    const WIDE: f32 = 4.;
    let history = page.history();
    let Some((now, ..)) = history.back().filter(|_| history.len() > 1) else {
        return;
    };
    let span = model::HISTORY / BARS;
    let bars: Vec<Option<f32>> = (0..BARS)
        .rev()
        .map(|back| {
            let known: Vec<f32> = (history.iter())
                .filter(|(then, ..)| {
                    let age = now.saturating_duration_since(*then);
                    age >= span * back && age < span * (back + 1)
                })
                .filter_map(|(_, cpu, memory)| if of_cpu { *cpu } else { *memory })
                .collect();
            let mean = known.iter().sum::<f32>() / known.len() as f32;
            (!known.is_empty()).then(|| mean.clamp(0., 1.))
        })
        .skip_while(Option::is_none)
        .collect();
    let size = vec2(bars.len() as f32 * WIDE, 16.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let ink = ui.visuals().weak_text_color();
    for (at, share) in bars.into_iter().enumerate() {
        let Some(share) = share else {
            continue;
        };
        let left = rect.left() + at as f32 * WIDE;
        let top = rect.bottom() - 1. - share * (rect.height() - 1.);
        let bar = Rect::from_min_max(pos2(left, top), pos2(left + WIDE - 1., rect.bottom()));
        ui.painter().rect_filled(bar, 0., ink);
    }
}

/// The workspaces, their agents and their jobs.
fn list(ui: &mut Ui, page: &Readings, busy: &Busy, reveal: Option<usize>) -> Option<Act> {
    ui.spacing_mut().item_spacing.y = 0.;
    let visuals = ui.visuals();
    let (text, weak) = (visuals.text_color(), visuals.weak_text_color());
    let hover = visuals.widgets.hovered.weak_bg_fill;
    let picked = visuals.selection.bg_fill.gamma_multiply(0.35);
    let first = page.readings < 2;
    let act_wide = 104.;
    let cpu_wide = width(ui, "at least 100%", 13.) + 16.;
    let memory_wide = width(ui, "at least 99.9 GB", 13.) + 16.;
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let cpu_right = head.right() - act_wide;
    let memory_right = cpu_right - cpu_wide;
    let title = head.left_center();
    words(
        ui,
        head,
        title,
        Align2::LEFT_CENTER,
        "Workspaces",
        12.,
        weak,
    );
    for (right, name) in [(memory_right, "Memory"), (cpu_right, "CPU")] {
        let at = pos2(right, head.center().y);
        words(ui, head, at, Align2::RIGHT_CENTER, name, 12., weak);
    }
    let mut act = None;
    let mut outside = false;
    // Those of another machine that are in no box here come after Everything else.
    let mut past = false;
    for (n, line) in page.lines().iter().enumerate() {
        let away = matches!(line.key, Row::Away(_));
        // Those that are on other machines and in no box here, under a heading of their own.
        past |= matches!(line.key, Row::Elsewhere);
        if past && away && line.depth == 0 && !outside {
            outside = true;
            let size = vec2(ui.available_width(), ROW + 8.);
            let (head, _) = ui.allocate_exact_size(size, Sense::hover());
            let at = head.left_bottom() - vec2(0., ROW / 2.);
            let said = "On other machines";
            words(ui, head, at, Align2::LEFT_CENTER, said, 12., weak);
        }
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        // By what it shows, not where: a row come to this place is another.
        let id = egui::Id::unique(("monitor-row", format!("{:?}", line.key)));
        let response = ui.interact(row, id, Sense::click());
        // Desktop stops nothing, and a job says why, or where to, under the pointer.
        let response = match line.why.as_ref().filter(|_| !away) {
            Some(why) => response.on_hover_text(why),
            None => response,
        };
        #[cfg(all(feature = "visual", unix))]
        if away && line.under.is_some() {
            let seen = ui.clip_rect().contains_rect(row);
            ui.data_mut(|data| data.insert_temp(egui::Id::unique(BOXED_IN_VIEW), seen));
        }
        if reveal == Some(n) {
            response.scroll_to_me(None);
        }
        if response.clicked() {
            act = Some(Act::Pick(line.key.clone()));
        }
        let chosen = page.picked.as_ref() == Some(&line.key);
        if chosen || ui.rect_contains_pointer(row) {
            let back = if chosen { picked } else { hover };
            // The ground reaches past the words, which stand on the page's left edge.
            ui.painter()
                .rect_filled(row.expand2(vec2(8., 0.)), 4., back);
        }
        let middle = row.center().y;
        let x = row.left() + f32::from(line.depth) * 24.;
        let chevron = matches!(
            line.icon.0,
            cellix_render::Icon::ChevronDown | cellix_render::Icon::ChevronRight
        );
        if chevron {
            let open = line.icon.0 == cellix_render::Icon::ChevronDown;
            let at = pos2(x + 5., middle);
            let points = if open {
                [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
            } else {
                [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
            };
            let points = points.map(|p| at + p).to_vec();
            ui.painter()
                .add(egui::Shape::line(points, Stroke::new(1.4, weak)));
        } else {
            mark(ui, pos2(x + 6., middle), line.icon.0, weak);
        }
        let quiet = line.ended
            || line.unsure
            || matches!(
                line.key,
                Row::Own(_) | Row::Folder(_) | Row::Unknown(..) | Row::Elsewhere
            );
        let ink = if quiet { weak } else { text };
        // Its button stands after the figures; a path that lost bytes names nothing to open.
        let go = line.act.clone().filter(|act| match act {
            Act::GoTo(folder, socket) => whole(folder).is_some() && whole(socket).is_some(),
            Act::Open(_) => true,
            _ => false,
        });
        let name_end = Rect::from_min_max(row.min, pos2(memory_right - memory_wide, row.max.y));
        let at = pos2(x + 20., middle);
        if matches!(line.key, Row::Place(_) | Row::Box(_)) {
            let top = at - vec2(0., 8.);
            self::name(ui, name_end, top, &line.name, 13., ink);
        } else {
            words(ui, name_end, at, Align2::LEFT_CENTER, &line.name, 13., ink);
        }
        let after = at.x + width(ui, &line.name, 13.) + 6.;
        // Whole or not at all: a cut age says nothing.
        let note = (model::notes(line).into_iter())
            .map(|said| format!("· {said}"))
            .find(|note| after + width(ui, note, 12.) <= name_end.right());
        if let Some(note) = note {
            let at = pos2(after, middle);
            words(ui, name_end, at, Align2::LEFT_CENTER, &note, 12., weak);
        }
        let (memory, cpu) = model::cells(line, busy.machine.cores, first);
        for (right, said) in [(memory_right, memory), (cpu_right, cpu)] {
            let ink = if said == "not known" { weak } else { ink };
            let at = pos2(right, middle);
            words(ui, row, at, Align2::RIGHT_CENTER, &said, 13., ink);
        }
        if let Some(go) = go {
            let button = Rect::from_center_size(
                pos2(row.right() - act_wide / 2., middle),
                vec2(act_wide - 24., ROW - 4.),
            );
            let pressed = ui.interact(
                button,
                egui::Id::unique(("monitor-go", format!("{go:?}"))),
                Sense::click(),
            );
            if pressed.hovered() {
                ui.painter().rect_filled(button, 4., hover);
            }
            let at = button.center();
            words(ui, button, at, Align2::CENTER_CENTER, go.label(), 12., weak);
            if pressed.clicked() {
                act = Some(go);
            }
        }
        // Why it has no number stands under it, in view: there is nothing else to read of it.
        // The room stays when the reason goes, so no row below moves under the pointer.
        if away {
            let size = vec2(ui.available_width(), ROW - 6.);
            let (under, _) = ui.allocate_exact_size(size, Sense::hover());
            let at = pos2(
                under.left() + f32::from(line.depth) * 24. + 20.,
                under.center().y,
            );
            if let Some(why) = &line.why {
                words(ui, under, at, Align2::LEFT_CENTER, why, 12., weak);
            }
        }
    }
    act
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// A stand-in for the CLI that says its process number, runs `body`, and is one of a kind.
    fn fake(dir: &Path, body: &str) -> (PathBuf, PathBuf) {
        let pids = dir.join("pids");
        let body = format!("#!/bin/sh\necho $$ >> '{}'\n{body}\n", pids.display());
        crate::bootstrap::tests::executable(dir, "cellix", &body);
        (dir.join("cellix"), pids)
    }

    fn pids(path: &Path) -> Vec<libc::pid_t> {
        let said = std::fs::read_to_string(path).unwrap_or_default();
        said.lines().filter_map(|pid| pid.parse().ok()).collect()
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let from = Instant::now();
        while !done() {
            assert!(from.elapsed() < Duration::from_secs(20), "never: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn gone(pid: libc::pid_t) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        unsafe { libc::kill(pid, 0) != 0 }
    }

    const HELLO: &str = r#"echo '{"cellix_machine":2}'"#;

    #[test]
    fn desktop_says_why_the_machine_cant_be_read() {
        for (body, why) in [
            ("echo 'unknown command' >&2; exit 2", "unknown command"),
            ("exit 0", "too old"),
            (r#"echo '{"cellix_machine":9}'; cat >/dev/null"#, "form 9"),
            (
                &format!("{HELLO}; echo 'not a reading'; cat >/dev/null"),
                "can't be read",
            ),
            (&format!("{HELLO}; printf '{{\"mach'"), "ended"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (cli, _) = fake(dir.path(), body);
            let ctx = Context::default();
            let mut monitor = Monitor::default();
            until(why, || {
                monitor.poll(true, || cli.clone(), &ctx);
                monitor.failed.is_some()
            });
            let failed = monitor.failed.clone().unwrap();
            assert!(failed.contains(why), "{body}: {failed}");
            assert!(monitor.reader.is_none() && monitor.readings.busy().is_none());
        }
    }

    /// Opened and shut as fast as can be, one reader at a time, and none is left.
    #[test]
    fn desktop_leaves_no_machine_reader_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (cli, said) = fake(dir.path(), &format!("{HELLO}; exec cat >/dev/null"));
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        for _ in 0..8 {
            monitor.poll(true, || cli.clone(), &ctx);
            monitor.poll(true, || cli.clone(), &ctx);
            monitor.poll(false, || cli.clone(), &ctx);
        }
        monitor.poll(true, || cli.clone(), &ctx);
        until("all started", || pids(&said).len() == 9);
        drop(monitor);
        for pid in pids(&said) {
            until("its end", || gone(pid));
        }
    }

    #[test]
    fn desktop_counts_a_machine_readings_age_from_when_it_came() {
        let (tell, lines) = std::sync::mpsc::channel();
        let came = Instant::now()
            .checked_sub(QUIET + Duration::from_secs(1))
            .unwrap();
        tell.send((came, Ok(Busy::default()))).unwrap();
        let mut monitor = Monitor {
            reader: Some(Reader {
                stdin: None,
                child: None,
                lines,
                heard: Instant::now(),
            }),
            ..Monitor::default()
        };
        monitor.poll(
            true,
            || unreachable!("it has a reader"),
            &Context::default(),
        );
        let why = monitor.failed.expect("taken late, it's still old");
        assert!(why.contains("6 seconds"), "{why}");
        drop(tell);
    }

    /// A machine short of memory whose heaviest job is `lead`'s of two agents.
    fn leads(lead: &str) -> Busy {
        use cellix_components::machine::{Held, Job, Load, Machine, ProcId, Workspace};
        let load = |gib: u64| Load {
            cpu: Some(0.1),
            memory: Some(gib << 30),
            resident: None,
            unknown: 0,
            cpu_unknown: 0,
        };
        let held = |name: &str, pid: u32| {
            let gib = if name == lead { 8 } else { 2 };
            Held {
                socket: format!("/made-up/{name}.sock").into(),
                name: name.into(),
                kind: "claude".into(),
                load: load(gib),
                jobs: vec![Job {
                    id: ProcId { pid, started: 1 },
                    words: "cargo test".into(),
                    since: Duration::from_secs(60),
                    load: load(gib),
                    stops: false,
                    stop: None,
                }],
            }
        };
        Busy {
            machine: Machine {
                cores: 8,
                memory_total: Some(32 << 30),
                memory_free: Some(1 << 30),
                short: true,
                ..Machine::default()
            },
            workspaces: vec![Workspace {
                folder: "/made-up/harbor".into(),
                load: load(10),
                sessions: vec![held("Ada", 10), held("Bob", 11)],
                own: Load::default(),
                folder_other: Load::default(),
                ..Workspace::default()
            }],
            elsewhere: load(4),
            ..Busy::default()
        }
    }

    /// One frame of the page: what it asks for, and where the headline's button for `name` is.
    fn frame(
        ctx: &Context,
        monitor: &mut Monitor,
        events: Vec<egui::Event>,
    ) -> (Option<Act>, Option<Pos2>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
            events,
            ..Default::default()
        };
        let mut act = None;
        let output = crate::tests::headless(ctx, input, |ui| act = draw(ui, monitor));
        let at = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(t) if t.galley.text() == "Go to Ada" => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        });
        (act, at)
    }

    fn button(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    /// Another agent taking the lead under a press never gets it.
    #[test]
    fn desktop_presses_only_what_the_machine_page_showed() {
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        monitor.readings.take(leads("Ada"), false, Instant::now());
        frame(&ctx, &mut monitor, vec![]);
        let at = frame(&ctx, &mut monitor, vec![]).1.expect("Go to Ada");
        let go = || {
            Some(Act::GoTo(
                "/made-up/harbor".into(),
                "/made-up/Ada.sock".into(),
            ))
        };
        frame(&ctx, &mut monitor, vec![egui::Event::PointerMoved(at)]);
        // With nothing changed under it, the press is Ada's.
        let down = frame(&ctx, &mut monitor, vec![button(at, true)]).0;
        let up = frame(&ctx, &mut monitor, vec![button(at, false)]).0;
        assert_eq!(down.or(up), go());
        let held = frame(&ctx, &mut monitor, vec![button(at, true)]).0;
        assert_eq!(held, None);
        monitor.readings.take(leads("Bob"), false, Instant::now());
        assert_eq!(frame(&ctx, &mut monitor, vec![]).0, None);
        assert_eq!(frame(&ctx, &mut monitor, vec![button(at, false)]).0, None);
        // A press that arrives with the swap is on what was shown before it, or on nothing.
        monitor.readings.take(leads("Ada"), false, Instant::now());
        frame(&ctx, &mut monitor, vec![]);
        frame(&ctx, &mut monitor, vec![]);
        monitor.readings.take(leads("Bob"), false, Instant::now());
        let both = vec![button(at, true), button(at, false)];
        let (first, _) = frame(&ctx, &mut monitor, both);
        let (next, _) = frame(&ctx, &mut monitor, vec![]);
        for act in [first, next].into_iter().flatten() {
            assert_eq!(Some(act), go());
        }
    }

    #[test]
    fn desktop_keeps_the_machine_list_in_place_whatever_the_headline_says() {
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        let at = |ctx: &Context, monitor: &mut Monitor| {
            frame(ctx, monitor, vec![]);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
                ..Default::default()
            };
            let output = crate::tests::headless(ctx, input, |ui| drop(draw(ui, monitor)));
            let found = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.text() == "Workspaces" => Some(t.pos.y),
                _ => None,
            });
            found.expect("the list's head")
        };
        monitor.readings.take(leads("Ada"), false, Instant::now());
        let before = at(&ctx, &mut monitor);
        // A job said at length, and a part, so the headline says more.
        let mut long = leads("Ada");
        long.partial = true;
        long.workspaces[0].sessions[0].jobs[0].words = "cargo test ".repeat(20);
        monitor.readings.take(long, false, Instant::now());
        assert_eq!(at(&ctx, &mut monitor), before);
    }

    #[test]
    fn desktop_heads_only_other_machines_workspaces_as_on_other_machines() {
        use cellix_components::machine::{Away, Untold};
        let ctx = Context::default();
        let away = |name: &str, machine: Option<&str>| Away {
            key: name.into(),
            name: name.into(),
            machine: machine.map(Into::into),
            within: None,
            why: Untold::NotListed,
        };
        for (open, headed) in [
            (vec![away("quill", None)], false),
            (vec![away("atlas", Some("lab")), away("quill", None)], true),
        ] {
            let mut monitor = Monitor::default();
            monitor.readings.take(leads("Ada"), false, Instant::now());
            monitor.readings.open_elsewhere(open, false);
            let mut texts = Vec::new();
            // Twice: the first frame only measures.
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 2000.))),
                    ..Default::default()
                };
                let output = crate::tests::headless(&ctx, input, |ui| drop(draw(ui, &mut monitor)));
                texts = (output.shapes.iter())
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                        _ => None,
                    })
                    .collect();
            }
            assert!(texts.iter().any(|t| t == "quill"), "{texts:?}");
            let heading = texts.iter().any(|t| t == "On other machines");
            assert_eq!(heading, headed, "{texts:?}");
        }
    }

    #[test]
    fn desktop_cuts_no_word_of_a_narrow_part_whose_size_is_partial() {
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        let mut busy = leads("Ada");
        busy.workspaces[0].sessions.truncate(1);
        let job = &mut busy.workspaces[0].sessions[0].jobs[0];
        job.words = "cargo test --workspace --no-fail-fast -- a_long_name".into();
        // All its workspace holds, some of it unread: one part, the size "at least" it.
        job.load.memory = Some(4 << 30);
        job.load.unknown = 1;
        let load = job.load;
        busy.workspaces[0].sessions[0].load = load;
        busy.workspaces[0].load = load;
        monitor.readings.take(busy, false, Instant::now());
        // Narrow widths, so that in one the part has room for "at least" and for the size, and
        // none for both on a line.
        for wide in (240..620).step_by(3) {
            let mut cut = Vec::new();
            // Twice: the first frame only measures.
            for _ in 0..2 {
                let size = vec2(wide as f32, 2000.);
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    ..Default::default()
                };
                let output = crate::tests::headless(&ctx, input, |ui| drop(draw(ui, &mut monitor)));
                cut = (output.shapes.iter())
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) => {
                            let bottom = t.pos.y + t.galley.size().y;
                            (bottom > shape.clip_rect.bottom() + 0.5)
                                .then(|| t.galley.text().to_string())
                        }
                        _ => None,
                    })
                    .collect();
            }
            assert!(cut.is_empty(), "{wide}: {cut:?}");
        }
    }

    #[test]
    fn desktop_says_why_a_connected_workspace_in_a_box_has_no_numbers_and_opens_it() {
        use cellix_components::machine::{Away, BoxKind, LinuxBox, Load, ProcId, Untold};
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        let mut busy = leads("Ada");
        let id = ProcId {
            pid: 40,
            started: 1,
        };
        busy.boxes = vec![LinuxBox {
            id,
            kind: BoxKind::Vitrine,
            tie: None,
            load: Load {
                memory: Some(5 << 30),
                ..Load::default()
            },
        }];
        monitor.readings.take(busy, false, Instant::now());
        let maven = Away {
            key: "maven-key".into(),
            name: "maven".into(),
            machine: Some("orchard".into()),
            within: Some(id),
            why: Untold::NotRead,
        };
        monitor.readings.open_elsewhere(vec![maven], false);
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 2000.))),
                events,
                ..Default::default()
            };
            let mut act = None;
            let output = crate::tests::headless(&ctx, input, |ui| act = draw(ui, &mut monitor));
            let texts: Vec<(String, Pos2)> = (output.shapes.iter())
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) => {
                        Some((t.galley.text().to_string(), t.pos + t.galley.size() / 2.))
                    }
                    _ => None,
                })
                .collect();
            (texts, act)
        };
        frame(Vec::new());
        let (texts, _) = frame(Vec::new());
        // Under Vitrine's row of the list, in this order.
        let at = |from: usize, word: &str| {
            let found = texts.iter().skip(from).position(|(text, _)| text == word);
            from + found.unwrap_or_else(|| panic!("{word:?} after {from} in {texts:?}"))
        };
        let list = at(0, "Workspaces");
        let name = at(at(list, "Vitrine"), "maven");
        let why = at(name, "This page doesn’t read its numbers yet.");
        let open = at(name, "Open");
        // Not further down, under "On other machines".
        let end = at(name, "Everything else");
        assert!(why < end && open < end, "{texts:?}");
        let open = texts[open].1;
        let button = |pressed| egui::Event::PointerButton {
            pos: open,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(open), button(true)]);
        let (_, act) = frame(vec![button(false)]);
        assert!(matches!(&act, Some(Act::Open(key)) if key == "maven-key"));
    }

    #[test]
    fn desktop_keeps_a_held_away_row_where_it_was_as_the_one_above_changes() {
        use cellix_components::machine::{Away, Untold};
        let ctx = Context::default();
        let away = |name: &str| Away {
            key: name.into(),
            name: name.into(),
            machine: Some("lab".into()),
            within: None,
            why: Untold::NotRead,
        };
        let mut monitor = Monitor::default();
        monitor.readings.take(leads("Ada"), false, Instant::now());
        let open = vec![away("atlas"), away("kite")];
        monitor.readings.open_elsewhere(open, false);
        let y = |monitor: &mut Monitor| -> f32 {
            let mut at = None;
            // Twice: the first frame only measures.
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 2000.))),
                    ..Default::default()
                };
                let output = crate::tests::headless(&ctx, input, |ui| drop(draw(ui, monitor)));
                at = output.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.text() == "kite" => Some(t.pos.y),
                    _ => None,
                });
            }
            at.expect("kite is drawn")
        };
        let before = y(&mut monitor);
        monitor.readings.open_elsewhere(vec![away("kite")], true);
        monitor.readings.take(leads("Ada"), true, Instant::now());
        assert_eq!(y(&mut monitor), before);
        // And as one open here that the reading lacked, above it, becomes listed.
        let mut monitor = Monitor::default();
        monitor.readings.take(leads("Ada"), false, Instant::now());
        let here = Away {
            machine: None,
            why: Untold::NotListed,
            ..away("quill")
        };
        monitor
            .readings
            .open_elsewhere(vec![here, away("kite")], false);
        let before = y(&mut monitor);
        monitor.readings.open_elsewhere(vec![away("kite")], true);
        monitor.readings.take(leads("Ada"), true, Instant::now());
        assert_eq!(y(&mut monitor), before);
    }

    #[cfg(unix)]
    #[test]
    fn desktop_keeps_what_a_scene_waits_for_when_the_reading_fails() {
        for awaits in [Awaits::InItsBox, Awaits::Sign] {
            let mut monitor = Monitor {
                awaits,
                ..Monitor::default()
            };
            assert!(!monitor.lost());
            monitor.fail("The reading ended.".into());
            assert!(monitor.awaits == awaits && monitor.lost());
        }
        let mut plain = Monitor::default();
        plain.fail("The reading ended.".into());
        assert!(!plain.lost());
    }

    #[test]
    fn desktop_folds_small_boxes_in_a_narrow_picture_of_an_idle_machine() {
        use cellix_components::machine::{BoxKind, LinuxBox, Load, ProcId};
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        let mut busy = leads("Ada");
        busy.machine.cpu = Some(0.1);
        busy.elsewhere.cpu = Some(0.0);
        busy.boxes = (20..23)
            .map(|pid| LinuxBox {
                id: ProcId { pid, started: 1 },
                kind: BoxKind::Vitrine,
                tie: None,
                load: Load {
                    cpu: Some(0.0),
                    // Three in one have room for their words; one alone has none.
                    memory: Some(5 << 28),
                    ..Load::default()
                },
            })
            .collect();
        monitor.readings.take(busy, false, Instant::now());
        for by_cpu in [false, true] {
            monitor.readings.order_by(by_cpu);
            let mut texts = Vec::new();
            // Twice: the first frame only measures.
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 720.))),
                    ..Default::default()
                };
                let output = crate::tests::headless(&ctx, input, |ui| drop(draw(ui, &mut monitor)));
                texts = (output.shapes.iter())
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                        _ => None,
                    })
                    .collect();
            }
            let folded = texts.iter().any(|t| t == "3 more");
            assert_eq!(folded, !by_cpu, "{by_cpu}: {texts:?}");
        }
    }

    #[test]
    fn desktop_says_the_heaviest_job_in_short_where_the_sentence_would_be_cut() {
        let ctx = Context::default();
        let mut monitor = Monitor::default();
        let mut busy = leads("Ada");
        busy.machine.short = true;
        busy.workspaces[0].sessions[0].jobs[0].words = "cargo test --workspace --release".into();
        monitor.readings.take(busy.clone(), false, Instant::now());
        let headline = model::headline(&busy, false);
        let (most, short) = (headline.most.unwrap(), headline.most_short.unwrap());
        for (wide, said) in [(1400., &most), (720., &short)] {
            let mut texts = Vec::new();
            // Twice: the first frame only measures.
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(wide, 720.))),
                    ..Default::default()
                };
                let output = crate::tests::headless(&ctx, input, |ui| drop(draw(ui, &mut monitor)));
                texts = (output.shapes.iter())
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                        _ => None,
                    })
                    .collect();
            }
            assert!(texts.iter().any(|t| t == said), "{wide}: {texts:?}");
        }
    }
}
