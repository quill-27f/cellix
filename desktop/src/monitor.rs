//! Desktop's Machine page (#381): how busy the machine Desktop runs on is, and whose work it
//! is. The sums and words are the terminal page's own (`cellix_components::machine_page`).
//!
//! The reading is Cellix's: `cellix --desktop-sessions machine`, run by the CLI Desktop runs elsewhere, one
//! line each two seconds. It runs only while the page is up and ends as its stdin closes.

use super::*;
use cellix_components::machine::{Busy, busy_of, version_of};
use cellix_components::machine_page::{self as model, Act, Key as Row, Page as Readings};
use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::io::{BufRead, Read as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The form of the lines this Desktop reads.
const FORM: u32 = 1;
/// With no line for this long, the reading is not coming.
const QUIET: Duration = Duration::from_secs(6);
/// No line of a reading is near this long.
const LONGEST: u64 = 4 << 20;
/// A reader told to end that hasn't by then is ended.
const GRACE: Duration = Duration::from_secs(5);
const ROW: f32 = 28.;
/// The height of the line over the picture.
const HEAD: f32 = 30.;
const NARROW: f32 = 720.;

/// The reader process, one to a window, ended when dropped.
struct Reader {
    /// Closing it is how the reader is told to end.
    stdin: Option<ChildStdin>,
    child: Option<Child>,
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

/// What a window keeps of its Machine page.
#[derive(Default)]
pub(super) struct Monitor {
    readings: Readings,
    reader: Option<Reader>,
    /// Why there is no reading, until Try Again or the page is opened anew.
    failed: Option<String>,
    /// Whether the pointer was on the list at the last frame, where rows mustn't move.
    over_list: bool,
    /// The row the keys went to, to be scrolled into view.
    reveal: Option<usize>,
}

impl Monitor {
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
        *self = Self {
            failed: Some(why),
            ..Self::default()
        };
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
        // The scene's picture, once a reading is on the page: the second frame's, which the
        // other scenes take, comes before the reader's first line.
        #[cfg(all(feature = "visual", unix))]
        if std::env::var_os("CELLIX_SCENE_CAPTURE").is_some()
            && (self.monitor.readings.busy().is_some() || self.monitor.failed.is_some())
        {
            crate::visual::capture(ui.ctx(), "Machine");
        }
        if again {
            self.monitor = Monitor::default();
            ui.ctx().request_repaint();
        }
        match act {
            Some(Act::Pick(row)) => self.monitor.readings.press(row),
            Some(Act::GoTo(folder, socket)) => self.go_to_session(&folder, &socket),
            // There is no Stop yet: no job says it can be.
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
        ui.heading("Machine");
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
            let said = egui::RichText::new(&headline.said).strong().size(16.);
            let said = if busy.machine.short {
                said.color(amber)
            } else {
                said
            };
            ui.add(egui::Label::new(said).truncate());
            if let Some(most) = &headline.most {
                let most = egui::RichText::new(most).color(weak);
                ui.add(egui::Label::new(most).truncate());
            }
        });
    });
    ui.horizontal(|ui| {
        let by_cpu = monitor.readings.by_cpu;
        ui.colored_label(weak, model::picture_title(by_cpu));
        for (name, cpu) in [("Memory", false), ("CPU", true)] {
            if ui.selectable_label(by_cpu == cpu, name).clicked() {
                monitor.readings.order_by(cpu);
            }
        }
        // Beside the heading, where it moves nothing.
        if let Some(said) = model::over(&busy, narrow).filter(|_| !by_cpu) {
            ui.add(egui::Label::new(egui::RichText::new(said).color(weak)).truncate());
        }
    });
    if let Some(row) = picture(ui, &monitor.readings, &busy, narrow) {
        act = Some(Act::Pick(row));
    }
    figures(ui, &monitor.readings, &busy, narrow);
    let reveal = monitor.reveal.take();
    // Its line is kept when there's nothing to say, so the rows under it stay where they are.
    let lacks = model::incomplete(&busy);
    let said = if lacks { model::INCOMPLETE } else { " " };
    ui.add(egui::Label::new(egui::RichText::new(said).color(weak)).truncate());
    let list = ui.scope(|ui| list(ui, &monitor.readings, &busy, reveal));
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

/// The areas side by side, each as wide as its share; gives the row a press on one picks.
fn picture(ui: &mut Ui, page: &Readings, busy: &Busy, narrow: bool) -> Option<Row> {
    let Some((whole, areas)) = model::areas(page, busy, narrow) else {
        ui.label("Not known yet");
        return None;
    };
    let size = vec2(ui.available_width(), if narrow { 96. } else { 148. });
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let visuals = ui.visuals();
    let (text, weak) = (visuals.text_color(), visuals.weak_text_color());
    let line = visuals.widgets.noninteractive.bg_stroke;
    let fill = visuals.faint_bg_color;
    let raised = visuals.widgets.inactive.weak_bg_fill;
    let amber = crate::alerts::approval_colour(ui);
    const GAP: f32 = 2.;
    let shares = model::shares(whole, &areas);
    let across = rect.width() - GAP * areas.len().saturating_sub(1) as f32;
    let mut at = rect.left();
    let mut pressed = None;
    for (area, share) in areas.iter().zip(shares) {
        let wide = (across * share as f32).max(0.);
        let block = Rect::from_min_size(pos2(at, rect.top()), vec2(wide, rect.height()));
        at += wide + GAP;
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
        ui.painter()
            .rect_stroke(block, 4., border, StrokeKind::Inside);
        let room = block.shrink(9.);
        // Whole or not at all: where they don't fit, the pointer and the list say them.
        // "Everything else" has a short word for where the long one doesn't fit.
        let name = match area.look {
            model::Look::Else if width(ui, &area.name, 13.) > room.width() => "Else",
            _ => &area.name,
        };
        if width(ui, name, 13.) <= room.width() && width(ui, &area.said, 12.) <= room.width() {
            let ink = if area.look == model::Look::Workspace {
                text
            } else {
                weak
            };
            words(ui, block, room.min, Align2::LEFT_TOP, name, 13., ink);
            let under = room.min + vec2(0., 20.);
            words(ui, block, under, Align2::LEFT_TOP, &area.said, 12., weak);
        }
        let total: f64 = area.parts.iter().map(|p| p.value).sum();
        if total <= 0. || wide < 24. {
            continue;
        }
        let foot = Rect::from_min_max(
            pos2(
                block.left() + GAP,
                block.bottom() - if narrow { 34. } else { 64. },
            ),
            block.right_bottom() - vec2(GAP, GAP),
        );
        let across = foot.width() - GAP * area.parts.len().saturating_sub(1) as f32;
        let mut x = foot.left();
        for part in &area.parts {
            let wide = (across * (part.value / area.value) as f32).max(0.);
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
            if !part.name.is_empty() && width(ui, &part.name, 12.) <= room.width() {
                words(ui, piece, room.min, Align2::LEFT_TOP, &part.name, 12., text);
                if !narrow && width(ui, &part.note, 12.) <= room.width() {
                    let under = room.min + vec2(0., 18.);
                    words(ui, piece, under, Align2::LEFT_TOP, &part.note, 12., weak);
                }
            }
        }
    }
    pressed
}

/// The machine's totals, with the last ten minutes of CPU and memory as small bars.
fn figures(ui: &mut Ui, page: &Readings, busy: &Busy, narrow: bool) {
    let weak = ui.visuals().weak_text_color();
    ui.horizontal_wrapped(|ui| {
        for (name, value, graph) in model::figures(page, busy, narrow) {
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
    let (rect, _) = ui.allocate_exact_size(vec2(BARS as f32 * WIDE, 16.), Sense::hover());
    let Some((now, ..)) = page.history().back() else {
        return;
    };
    let span = model::HISTORY / BARS;
    let ink = ui.visuals().weak_text_color();
    for bar in 0..BARS {
        let back = BARS - 1 - bar;
        let known: Vec<f32> = (page.history().iter())
            .filter(|(then, ..)| {
                let age = now.saturating_duration_since(*then);
                age >= span * back && age < span * (back + 1)
            })
            .filter_map(|(_, cpu, memory)| if of_cpu { *cpu } else { *memory })
            .collect();
        if known.is_empty() {
            continue;
        }
        let share = (known.iter().sum::<f32>() / known.len() as f32).clamp(0., 1.);
        let left = rect.left() + bar as f32 * WIDE;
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
    let title = head.left_center() + vec2(8., 0.);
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
    for (n, line) in page.lines().iter().enumerate() {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        // By what it shows, not where: a row come to this place is another.
        let id = egui::Id::unique(("monitor-row", format!("{:?}", line.key)));
        let response = ui.interact(row, id, Sense::click());
        if reveal == Some(n) {
            response.scroll_to_me(None);
        }
        if response.clicked() {
            act = Some(Act::Pick(line.key.clone()));
        }
        let chosen = page.picked.as_ref() == Some(&line.key);
        if chosen || ui.rect_contains_pointer(row) {
            let back = if chosen { picked } else { hover };
            ui.painter().rect_filled(row, 4., back);
        }
        let middle = row.center().y;
        let x = row.left() + 8. + f32::from(line.depth) * 24.;
        if matches!(line.key, Row::Place(_)) {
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
            _ => false,
        });
        let name_end = Rect::from_min_max(row.min, pos2(memory_right - memory_wide, row.max.y));
        let at = pos2(x + 20., middle);
        words(ui, name_end, at, Align2::LEFT_CENTER, &line.name, 13., ink);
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

    const HELLO: &str = r#"echo '{"cellix_machine":1}'"#;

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
}
