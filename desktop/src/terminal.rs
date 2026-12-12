//! Each view owns a PTY and a VT state machine. Bytes and replies never cross generations.
use crate::recovery::{Action, Failure, Profile, Recovery, State};
use alacritty_terminal::{
    event::{Event as Signal, EventListener, WindowSize},
    grid::Dimensions,
    grid::Scroll,
    index::{Boundary, Column, Point, Side},
    selection::{Selection, SelectionType},
    term::search::RegexSearch,
    term::{Config, Term, TermMode, cell::Flags, test::TermSize},
    vte::ansi::{Color, NamedColor, Processor, Rgb},
};
use egui::{Color32, Context, Event, Key, Modifiers, PointerButton, Rect, Ui, pos2, vec2};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    process::Command,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    thread,
    time::Duration,
};

struct Events(Sender<Signal>);
impl EventListener for Events {
    fn send_event(&self, event: Signal) {
        let _ = self.0.send(event);
    }
}

enum Output {
    Data(Vec<u8>),
    Exit(i32),
}
struct Session {
    master: Box<dyn MasterPty + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
    output: Receiver<Output>,
    input: SyncSender<Vec<u8>>,
    generation: u64,
    ended: bool,
    wake: std::sync::Arc<std::sync::OnceLock<Context>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.ended {
            let _ = self.killer.kill();
        }
    }
}

impl Session {
    fn start(command: Command, generation: u64, size: PtySize) -> Result<Self, String> {
        let mut cmd = CommandBuilder::new(command.get_program());
        cmd.args(command.get_args());
        if let Some(dir) = command.get_current_dir() {
            cmd.cwd(dir);
        }
        for name in [
            "CELLIX_HELD",
            "CELLIX_NAME",
            "CELLIX_AGENT",
            "TMUX",
            "STY",
            "KITTY_WINDOW_ID",
            "TERM_PROGRAM",
            "WEZTERM_PANE",
        ] {
            cmd.env_remove(name);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        let pty = native_pty_system()
            .openpty(size)
            .map_err(|e| e.to_string())?;
        let mut reader = pty.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut writer = pty.master.take_writer().map_err(|e| e.to_string())?;
        let mut child = pty.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        drop(pty.slave);
        let killer = child.clone_killer();
        let (send, output) = mpsc::sync_channel(64);
        let (input, receive) = mpsc::sync_channel::<Vec<u8>>(128);
        thread::spawn(move || {
            for data in receive {
                if writer
                    .write_all(&data)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let wake = std::sync::Arc::new(std::sync::OnceLock::<Context>::new());
        let output_ready = wake.clone();
        thread::spawn(move || {
            let mut buf = [0; 16384];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if send.send(Output::Data(buf[..n].to_vec())).is_err() {
                            break;
                        }
                        if let Some(ctx) = output_ready.get() {
                            ctx.request_repaint();
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let status = child.wait().map(|s| s.exit_code() as i32).unwrap_or(-1);
            let _ = send.send(Output::Exit(status));
            if let Some(ctx) = output_ready.get() {
                ctx.request_repaint();
            }
        });
        Ok(Self {
            master: pty.master,
            killer,
            output,
            input,
            generation,
            ended: false,
            wake,
        })
    }
}

fn screen(size: PtySize) -> (Term<Events>, Receiver<Signal>) {
    let (sender, receiver) = mpsc::channel();
    (
        Term::new(
            Config::default(),
            &TermSize::new(size.cols.into(), size.rows.into()),
            Events(sender),
        ),
        receiver,
    )
}

#[derive(Default)]
struct Snapshot {
    partial: Vec<u8>,
    items: Vec<crate::alerts::Item>,
    at: Option<std::time::Instant>,
}

impl Snapshot {
    // Limit both the number of items and the wire size. Preserve partial
    // reports across PTY reads, but never across a reconnect.
    fn receive(&mut self, data: &[u8]) {
        const PREFIX: &[u8] = b"\x1b]777;cellix;1;inbox;";
        for &byte in data {
            if self.partial.len() < PREFIX.len() {
                if byte == PREFIX[self.partial.len()] {
                    self.partial.push(byte);
                } else {
                    self.partial.clear();
                    if byte == 27 {
                        self.partial.push(byte);
                    }
                }
            } else if self.partial.last() == Some(&27) {
                self.partial.pop();
                if byte == b'\\'
                    && let Ok(items) = serde_json::from_slice::<Vec<crate::alerts::Item>>(
                        &self.partial[PREFIX.len()..],
                    )
                    && items.len() <= 100
                    && items.iter().all(|i| {
                        i.id.len() == 16
                            && i.id.bytes().all(|c| c.is_ascii_hexdigit())
                            && i.kind.len() < 32
                            && i.title.chars().count() <= 160
                            && !i.title.chars().any(char::is_control)
                    })
                {
                    self.items = items;
                    self.at = Some(std::time::Instant::now());
                }
                self.partial.clear();
                if byte == b']' {
                    self.partial.extend_from_slice(&PREFIX[..2]);
                }
            } else if self.partial.len() < 96 * 1024 {
                self.partial.push(byte);
            } else {
                self.partial.clear();
            }
        }
    }
}

pub struct Terminal {
    inbox: Snapshot,
    fresh: bool,
    recovery: Recovery,
    session: Option<Session>,
    screen: Term<Events>,
    events: Receiver<Signal>,
    parser: Processor,
    size: PtySize,
    focus: bool,
    light: bool,
    warning: Option<String>,
    offered: Option<String>,
    wheel: f32,
    find: Option<String>,
    found: bool,
    client: bool,
    sent_theme: Option<bool>,
}

impl Terminal {
    pub fn new(profile: Profile, identity: Option<String>) -> Self {
        let size = PtySize {
            rows: 32,
            cols: 100,
            pixel_width: 900,
            pixel_height: 640,
        };
        let (screen, events) = screen(size);
        let client = matches!(
            profile,
            Profile::Ssh { .. }
                | Profile::Local { .. }
                | Profile::Vitrine { .. }
                | Profile::RemoteCommand { .. }
        );
        let mut recovery = Recovery::new(profile, identity);
        let action = recovery.connect();
        let mut this = Self {
            inbox: Snapshot::default(),
            fresh: false,
            recovery,
            screen,
            events,
            size,
            parser: Processor::new(),
            session: None,
            focus: true,
            light: false,
            warning: None,
            offered: None,
            wheel: 0.,
            find: None,
            found: true,
            client,
            sent_theme: None,
        };
        this.act(action);
        this
    }

    fn act(&mut self, action: Option<Action>) {
        match action {
            Some(Action::Launch {
                generation,
                command,
            }) => {
                self.session = None;
                self.sent_theme = None;
                self.fresh = false;
                self.inbox.partial.clear();
                self.offered = None;
                self.warning = None;
                match Session::start(command, generation, self.size) {
                    Ok(session) => {
                        (self.screen, self.events) = screen(self.size);
                        self.parser = Processor::new();
                        self.session = Some(session);
                    }
                    Err(e) => {
                        self.warning = Some(format!("Could not open terminal · {e}"));
                        self.recovery.exited(generation, Failure::Ended);
                    }
                }
            }
            Some(Action::Cancel { generation }) => {
                if self
                    .session
                    .as_ref()
                    .is_some_and(|p| p.generation == generation)
                {
                    self.session = None;
                }
                self.offered = None;
            }
            None => {}
        }
    }

    pub fn alerts(&self) -> &[crate::alerts::Item] {
        &self.inbox.items
    }
    pub fn alerts_at(&self) -> Option<std::time::Instant> {
        self.inbox.at
    }
    pub fn live(&self) -> bool {
        self.fresh && self.recovery.input_enabled()
    }
    pub fn retry(&mut self) {
        let a = self.recovery.retry();
        self.act(a);
    }
    pub fn disconnect(&mut self) {
        let a = self.recovery.disconnect();
        self.act(a);
    }
    pub fn label(&self) -> String {
        self.recovery.label()
    }
    pub fn identity(&self) -> Option<&str> {
        self.recovery.identity()
    }
    pub fn diagnostics(&self) -> String {
        self.recovery.diagnostics()
    }

    pub(super) fn send(&mut self, data: Vec<u8>) {
        if let Some(p) = &self.session
            && p.input.try_send(data).is_err()
        {
            self.warning = Some("Terminal busy · input was not sent".into());
        }
    }

    pub(super) fn writable(&self) -> bool {
        self.recovery.input_enabled() || self.recovery.allows_authentication()
    }

    fn input(&mut self, data: Vec<u8>) {
        if self.writable() {
            self.screen.scroll_display(Scroll::Bottom);
            self.send(data);
        }
    }
    pub fn copy(&mut self, ctx: &Context) {
        if let Some(s) = self.screen.selection_to_string() {
            ctx.copy_text(s);
        } else {
            self.warning =
                Some("Select text to copy · hold Shift while dragging inside an app".into());
        }
    }
    pub fn paste(&mut self, ctx: &Context) {
        if self.writable() {
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                Ok(s) => self.paste_text(&s),
                Err(_) => self.warning = Some("Clipboard has no readable text".into()),
            }
            ctx.request_repaint();
            self.focus = true;
        }
    }
    fn paste_text(&mut self, text: &str) {
        let bracket = self.screen.mode().contains(TermMode::BRACKETED_PASTE);
        self.input(paste_bytes(text, bracket));
    }
    pub fn tick(&mut self, ctx: &Context) {
        self.light = !ctx.global_style().visuals.dark_mode;
        let action = self.recovery.tick();
        self.act(action);
        for index in 0..32 {
            let Some(p) = &mut self.session else {
                break;
            };
            p.wake.get_or_init(|| ctx.clone());
            let generation = p.generation;
            match p.output.try_recv() {
                Ok(Output::Data(data)) => {
                    self.parser.advance(&mut self.screen, &data);
                    let a = self.recovery.received(generation, &data);
                    self.act(a);
                    if self.client && self.recovery.input_enabled() {
                        let before = self.inbox.at;
                        self.inbox.receive(&data);
                        self.fresh |= self.inbox.at != before;
                    }
                    self.respond();
                    if index == 31 {
                        ctx.request_repaint();
                    }
                }
                Ok(Output::Exit(status)) => {
                    p.ended = true;
                    self.session = None;
                    let a = self.recovery.terminated(generation, status);
                    self.act(a);
                    break;
                }
                Err(_) => break,
            }
        }
        // Only a verified Cellix client accepts terminal background reports.
        // Never send them to a custom command, shell or SSH login prompt.
        if self.client && self.recovery.input_enabled() && self.sent_theme != Some(self.light) {
            let rgb = palette(257, self.light);
            self.send(
                format!(
                    "\x1b]11;rgb:{:04x}/{:04x}/{:04x}\x1b\\",
                    u16::from(rgb.r()) * 257,
                    u16::from(rgb.g()) * 257,
                    u16::from(rgb.b()) * 257
                )
                .into_bytes(),
            );
            self.sent_theme = Some(self.light);
        }
        if matches!(
            self.recovery.state(),
            State::Retrying | State::Connecting | State::Reattaching
        ) {
            ctx.request_repaint_after(Duration::from_millis(300));
        }
    }

    fn respond(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            let reply = match event {
                Signal::PtyWrite(s) => s,
                Signal::TextAreaSizeRequest(f) => f(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_width: self.size.pixel_width / self.size.cols,
                    cell_height: self.size.pixel_height / self.size.rows,
                }),
                Signal::ColorRequest(i, f) => {
                    let color = palette(i, self.light);
                    f(Rgb {
                        r: color.r(),
                        g: color.g(),
                        b: color.b(),
                    })
                }
                // Clipboard writes require a click. Never answer unsolicited clipboard reads.
                Signal::ClipboardStore(_, text) if self.recovery.input_enabled() => {
                    self.offered = Some(text);
                    continue;
                }
                _ => continue,
            };
            self.send(reply.into_bytes());
        }
    }

    fn search(&mut self, forward: bool) {
        let Some(query) = self.find.as_deref().filter(|s| !s.is_empty()) else {
            return;
        };
        let literal = query.chars().fold(String::new(), |mut s, c| {
            if r"\.^$*+?()[]{}|".contains(c) {
                s.push('\\');
            }
            s.push(c);
            s
        });
        let Ok(mut regex) = RegexSearch::new(&literal) else {
            self.found = false;
            return;
        };
        let selection = self
            .screen
            .selection
            .as_ref()
            .and_then(|s| s.to_range(&self.screen));
        let (origin, direction, side) = if forward {
            (
                selection.map_or_else(
                    || Point::new(self.screen.topmost_line(), Column(0)),
                    |s| s.end.add(&self.screen, Boundary::None, 1),
                ),
                Side::Right,
                Side::Left,
            )
        } else {
            (
                selection.map_or_else(
                    || Point::new(self.screen.bottommost_line(), self.screen.last_column()),
                    |s| s.start.sub(&self.screen, Boundary::None, 1),
                ),
                Side::Left,
                Side::Right,
            )
        };
        let hit = self
            .screen
            .search_next(&mut regex, origin, direction, side, None);
        self.found = hit.is_some();
        if let Some(range) = hit {
            let mut selected = Selection::new(SelectionType::Simple, *range.start(), Side::Left);
            selected.update(*range.end(), Side::Right);
            self.screen.selection = Some(selected);
            self.screen.scroll_to_point(*range.start());
        }
    }

    pub(super) fn focus_on_entry(&mut self, active: bool) {
        self.focus = active;
    }
    pub fn show(&mut self, ui: &mut Ui, font_size: f32) {
        let finding = self.find.is_some();
        if finding {
            ui.horizontal_wrapped(|ui| {
                ui.label("Find in terminal");
                let field = ui.text_edit_singleline(self.find.as_mut().unwrap());
                if field.changed() {
                    self.screen.selection = None;
                    self.search(false);
                }
                if ui.button("Previous").clicked() {
                    self.search(false);
                }
                if ui.button("Next").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    self.search(true);
                }
                if !self.found {
                    ui.label("No matches");
                }
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.find = None;
                    self.focus = true;
                }
            });
        }

        if self.recovery.state() == State::Manual
            && ui.button("Use this interactive session").clicked()
        {
            self.recovery.confirm_custom();
        }
        if self.recovery.state() != State::Manual && self.recovery.allows_authentication() {
            ui.label("Remote login · check the host before entering credentials");
        }
        if self.offered.is_some() {
            ui.horizontal(|ui| {
                if ui.button("Copy requested text to this computer").clicked()
                    && let Some(s) = self.offered.take()
                {
                    ui.ctx().copy_text(s);
                }
                if ui.button("Dismiss").clicked() {
                    self.offered = None;
                }
            });
        }
        if let Some(message) = self.warning.clone() {
            ui.horizontal(|ui| {
                ui.label(message);
                if ui.button("Dismiss").clicked() {
                    self.warning = None;
                }
            });
        }
        let font = egui::FontId::monospace(font_size.clamp(8., 64.));
        let cell = ui.fonts_mut(|f| vec2(f.glyph_width(&font, 'M'), f.row_height(&font).ceil()));
        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let cols = (rect.width() / cell.x).clamp(2., 1000.) as u16;
        let rows = (rect.height() / cell.y).clamp(1., 500.) as u16;
        let next = PtySize {
            rows,
            cols,
            pixel_width: rect.width() as u16,
            pixel_height: rect.height() as u16,
        };
        if self.size != next {
            self.screen.resize(TermSize::new(cols.into(), rows.into()));
            if let Some(p) = &self.session
                && let Err(e) = p.master.resize(next)
            {
                self.warning = Some(format!("Terminal resize failed · {e}"));
                return;
            }
            self.size = next;
            // A one-frame native capture must wait for the CLI's actual redraw.
            #[cfg(all(feature = "visual", unix))]
            if self.client && std::env::var_os("EFRAME_SCREENSHOT_TO").is_some() {
                for _ in 0..30 {
                    thread::sleep(Duration::from_millis(20));
                    self.tick(ui.ctx());
                }
            }
        }
        if response.clicked() || response.drag_started() || self.focus {
            response.request_focus();
            self.focus = false;
        }
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            )
        });
        if ui.is_enabled() && !finding {
            let events = ui.input(|i| i.events.clone());
            for e in events {
                self.event(
                    ui.ctx(),
                    e,
                    rect,
                    cell,
                    response.has_focus(),
                    response.hovered(),
                );
            }
        }
        let painter = ui.painter_at(rect);
        let base = palette(257, self.light);
        painter.rect_filled(rect, 0., base);
        let content = self.screen.renderable_content();
        let offset = content.display_offset as i32;
        for indexed in content.display_iter {
            let p = indexed.point;
            let c = indexed.cell;
            if c.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let origin = rect.min
                + vec2(
                    p.column.0 as f32 * cell.x,
                    (p.line.0 + offset) as f32 * cell.y,
                );
            let bounds = Rect::from_min_size(
                origin,
                if c.flags.contains(Flags::WIDE_CHAR) {
                    vec2(2. * cell.x, cell.y)
                } else {
                    cell
                },
            );
            let mut fg = color(c.fg, self.light);
            let mut bg = color(c.bg, self.light);
            if c.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if c.flags.contains(Flags::DIM) {
                fg = fg.gamma_multiply(0.65);
            }
            if content.selection.is_some_and(|s| s.contains(p)) {
                bg = Color32::from_rgb(50, 90, 148);
                fg = Color32::WHITE;
            }
            if bg != base {
                painter.rect_filled(bounds, 0., bg);
            }
            if c.c != ' ' && !c.flags.contains(Flags::HIDDEN) {
                let mut text = c.c.to_string();
                if let Some(marks) = c.zerowidth() {
                    text.extend(marks);
                }
                painter.text(origin, egui::Align2::LEFT_TOP, text, font.clone(), fg);
            }
            if c.flags.intersects(Flags::UNDERLINE | Flags::STRIKEOUT) {
                let y = if c.flags.contains(Flags::STRIKEOUT) {
                    bounds.center().y
                } else {
                    bounds.bottom() - 1.
                };
                painter.line_segment([pos2(bounds.left(), y), pos2(bounds.right(), y)], (1., fg));
            }
            if p == content.cursor.point
                && response.has_focus()
                && content.mode.contains(TermMode::SHOW_CURSOR)
                && self.writable()
            {
                painter.rect_filled(Rect::from_min_size(origin, vec2(2., cell.y)), 0., fg);
            }
        }
        response.context_menu(|ui| {
            if ui.button("Find in terminal").clicked() {
                self.find = Some(String::new());
                ui.close();
            }
            if ui.button("Copy selection to this computer").clicked() {
                self.copy(ui.ctx());
                ui.close();
            }
            if ui
                .add_enabled(
                    self.writable(),
                    egui::Button::new("Paste from this computer"),
                )
                .clicked()
            {
                self.paste(ui.ctx());
                ui.close();
            }
        });
    }
    fn event(
        &mut self,
        ctx: &Context,
        event: Event,
        rect: Rect,
        cell: egui::Vec2,
        focused: bool,
        hovered: bool,
    ) {
        let mode = *self.screen.mode();
        let mouse = mode.contains(TermMode::SGR_MOUSE) && mode.intersects(TermMode::MOUSE_MODE);
        let size = self.size;
        let point = |pos: egui::Pos2| {
            let x = ((pos.x - rect.left()) / cell.x)
                .floor()
                .clamp(0., (size.cols - 1) as f32) as i32;
            let y = ((pos.y - rect.top()) / cell.y)
                .floor()
                .clamp(0., (size.rows - 1) as f32) as i32;
            (x, y)
        };
        let report = |pos, button, down| {
            let (x, y) = point(pos);
            format!(
                "\x1b[<{button};{};{}{}",
                x + 1,
                y + 1,
                if down { 'M' } else { 'm' }
            )
            .into_bytes()
        };
        match event {
            Event::Copy if focused => self.copy(ctx),
            Event::Paste(text) if focused => self.paste_text(&text),
            Event::Ime(egui::ImeEvent::Commit(s)) | Event::Text(s) if focused => {
                self.input(s.into_bytes())
            }
            Event::Key {
                key,
                modifiers,
                pressed: true,
                ..
            } if focused => {
                if let Some(data) = key_bytes(key, modifiers, mode.contains(TermMode::APP_CURSOR)) {
                    self.input(data);
                }
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } if hovered && rect.contains(pos) => {
                if mouse && !modifiers.shift && self.recovery.input_enabled() {
                    let b = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Middle => 1,
                        PointerButton::Secondary => 2,
                        _ => return,
                    };
                    self.send(report(pos, b, pressed));
                } else if pressed && button == PointerButton::Primary {
                    let (x, y) = point(pos);
                    let p = Point::new(
                        alacritty_terminal::index::Line(
                            y - self.screen.grid().display_offset() as i32,
                        ),
                        alacritty_terminal::index::Column(x as usize),
                    );
                    self.screen.selection =
                        Some(Selection::new(SelectionType::Simple, p, Side::Left));
                }
            }
            Event::PointerMoved(pos) if hovered => {
                let (down, shift) = ctx.input(|i| (i.pointer.primary_down(), i.modifiers.shift));
                if mouse
                    && !shift
                    && self.recovery.input_enabled()
                    && (mode.contains(TermMode::MOUSE_MOTION)
                        || down && mode.contains(TermMode::MOUSE_DRAG))
                {
                    self.send(report(pos, if down { 32 } else { 35 }, true));
                } else if down {
                    let (x, y) = point(pos);
                    let p = Point::new(
                        alacritty_terminal::index::Line(
                            y - self.screen.grid().display_offset() as i32,
                        ),
                        alacritty_terminal::index::Column(x as usize),
                    );
                    if let Some(selection) = &mut self.screen.selection {
                        selection.update(p, Side::Right);
                    }
                }
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if hovered => {
                self.wheel += delta.y
                    * match unit {
                        egui::MouseWheelUnit::Point => 1. / cell.y,
                        egui::MouseWheelUnit::Line => 1.,
                        egui::MouseWheelUnit::Page => self.size.rows as f32,
                    };
                let lines = self.wheel.trunc() as i32;
                self.wheel -= lines as f32;
                if mouse && !modifiers.shift && self.recovery.input_enabled() {
                    if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                        for _ in 0..lines.unsigned_abs().min(64) {
                            self.send(report(pos, if lines > 0 { 64 } else { 65 }, true));
                        }
                    }
                } else {
                    self.screen.scroll_display(Scroll::Delta(lines));
                }
            }
            _ => {}
        }
    }
}

fn paste_bytes(s: &str, bracketed: bool) -> Vec<u8> {
    let s = s
        .replace(['\x1b', '\u{9b}', '\0'], "")
        .replace("\r\n", "\n");
    if bracketed {
        format!("\x1b[200~{s}\x1b[201~").into_bytes()
    } else {
        s.replace('\n', "\r").into_bytes()
    }
}

fn key_bytes(key: Key, m: Modifiers, application: bool) -> Option<Vec<u8>> {
    if m.mac_cmd {
        return None;
    }
    if m.ctrl && m.alt && key.name().len() == 1 {
        let c = key.name().to_ascii_lowercase().as_bytes()[0];
        let modifier = if m.shift { 8 } else { 7 };
        return Some(format!("\x1b[{c};{modifier}u").into_bytes());
    }
    if m.ctrl && key.name().len() == 1 {
        let c = key.name().as_bytes()[0].to_ascii_uppercase();
        if (64..=95).contains(&c) {
            return Some(vec![c & 31]);
        }
    }
    let code = match key {
        Key::Enter => "\r",
        Key::Escape => "\x1b",
        Key::Tab if m.shift => "\x1b[Z",
        Key::Tab => "\t",
        Key::Backspace => "\x7f",
        Key::ArrowUp => "A",
        Key::ArrowDown => "B",
        Key::ArrowRight => "C",
        Key::ArrowLeft => "D",
        Key::Home => "H",
        Key::End => "F",
        Key::Delete => "\x1b[3~",
        Key::Insert => "\x1b[2~",
        Key::PageUp => "\x1b[5~",
        Key::PageDown => "\x1b[6~",
        Key::F1 => "\x1bOP",
        Key::F2 => "\x1bOQ",
        Key::F3 => "\x1bOR",
        Key::F4 => "\x1bOS",
        Key::F5 => "\x1b[15~",
        Key::F6 => "\x1b[17~",
        Key::F7 => "\x1b[18~",
        Key::F8 => "\x1b[19~",
        Key::F9 => "\x1b[20~",
        Key::F10 => "\x1b[21~",
        Key::F11 => "\x1b[23~",
        Key::F12 => "\x1b[24~",
        Key::Space if m.ctrl => "\0",
        _ => return None,
    };
    if code.as_bytes()[0].is_ascii_uppercase() {
        let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl);
        return Some(
            if modifier > 1 {
                format!("\x1b[1;{modifier}{code}")
            } else {
                format!("\x1b{}{code}", if application { 'O' } else { '[' })
            }
            .into_bytes(),
        );
    }
    Some(code.as_bytes().to_vec())
}

fn color(c: Color, light: bool) -> Color32 {
    match c {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(n) => palette(n as usize, light),
        Color::Named(NamedColor::Background) => palette(257, light),
        Color::Named(n) => palette(n as usize, light),
    }
}
fn palette(i: usize, light: bool) -> Color32 {
    const BASIC: [u32; 16] = [
        0x1b1d22, 0xc54c53, 0x459655, 0xcc9528, 0x437dd7, 0xa36acc, 0x26a6a6, 0xcacdd4, 0x747780,
        0xf57881, 0x8cd497, 0xffd171, 0x80b6ff, 0xd4a0f4, 0x7dd6de, 0xffffff,
    ];
    match i {
        0..=15 => {
            let v = BASIC[i];
            Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
        }
        16..=231 => {
            let n = i - 16;
            let tone = |i: usize| [0, 95, 135, 175, 215, 255][i % 6];
            Color32::from_rgb(tone(n / 36), tone(n / 6), tone(n))
        }
        232..=255 => Color32::from_gray(8 + (i - 232) as u8 * 10),
        257 if light => Color32::from_rgb(247, 248, 251),
        257 => Color32::from_rgb(25, 27, 32),
        _ if light => Color32::from_gray(30),
        _ => Color32::from_gray(230),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_cannot_end_the_bracket_and_inject_a_second_command() {
        assert_eq!(
            paste_bytes("echo a\r\n\x1b[201~echo b", true),
            b"\x1b[200~echo a\n[201~echo b\x1b[201~"
        );
    }
    #[test]
    fn notifications_survive_fragmentation_and_clear_on_empty_snapshot() {
        let mut inbox = Snapshot::default();
        let bytes=b"\x1b]777;cellix;1;inbox;[{\"id\":\"0123456789abcdef\",\"kind\":\"Plan\",\"title\":\"Review\",\"needs\":true,\"age\":1}]\x1b\\";
        for chunk in bytes.chunks(3) {
            inbox.receive(chunk);
        }
        assert_eq!(inbox.items[0].title, "Review");
        inbox.receive(b"\x1b]777;cellix;1;inbox;[]\x1b\\");
        assert!(inbox.items.is_empty());
    }
    #[test]
    fn shell_keys_and_application_cursor() {
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, false), Some(vec![3]));
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, true).unwrap(),
            b"\x1bOA"
        );
    }
    #[cfg(unix)]
    #[test]
    fn a_real_shell_draws_text_in_the_terminal() {
        let mut t = Terminal::new(
            Profile::Custom {
                executable: "/bin/sh".into(),
                args: vec!["-c".into(), "printf 'hello world'".into()],
            },
            None,
        );
        let ctx = Context::default();
        for _ in 0..200 {
            t.tick(&ctx);
            if t.session.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let text: String = t
            .screen
            .renderable_content()
            .display_iter
            .map(|c| c.cell.c)
            .collect();
        assert!(text.contains("hello world"));
        t.find = Some("world".into());
        t.search(false);
        assert_eq!(t.screen.selection_to_string().as_deref(), Some("world"));
        t.find = Some("w.rld".into());
        t.search(true);
        assert!(!t.found);
    }
}
