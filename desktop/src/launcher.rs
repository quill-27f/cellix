//! Startup and cross-machine navigation. The same rows serve saved and open projects.
use super::*;
use egui::{
    Align2, FontId, Frame, Painter, Pos2, Rect, Response, RichText, Role, Sense, Stroke,
    StrokeKind, WidgetInfo, pos2, vec2,
};

struct Ink {
    text: Color32,
    muted: Color32,
    accent: Color32,
    card: Color32,
    line: Color32,
    tint: Color32,
    selected: Color32,
}

impl Ink {
    fn new(dark: bool) -> Self {
        let color = |d: u32, l: u32| {
            let [_, r, g, b] = (if dark { d } else { l }).to_be_bytes();
            Color32::from_rgb(r, g, b)
        };
        Self {
            text: color(0xe5e5ed, 0x282938),
            muted: color(0xa3a8b5, 0x5c6072),
            accent: color(0xb9a2f1, 0x604595),
            card: color(0x252831, 0xffffff),
            line: color(0x373a45, 0xd4d7e1),
            tint: color(0x302b3e, 0xebe4fa),
            selected: color(0x4d4265, 0xbba6e3),
        }
    }
}

#[derive(Clone, Copy)]
enum Icon {
    Folder,
    Server,
    Prompt,
    Laptop,
    History,
    Search,
    Chevron,
    Pencil,
}

impl Icon {
    fn for_kind(kind: Kind) -> Self {
        match kind {
            Kind::Local | Kind::Vitrine => Self::Laptop,
            Kind::Ssh | Kind::RemoteCommand => Self::Server,
            Kind::Shell | Kind::Custom => Self::Prompt,
        }
    }

    fn draw(self, p: &Painter, center: Pos2, size: f32, ink: Color32) {
        let scale = size / 24.;
        let pt = |x: f32, y: f32| center + vec2(x - 12., y - 12.) * scale;
        let pen = Stroke::new((1.65 * scale).max(1.25), ink);
        let line = |points: &[(f32, f32)]| {
            p.line(points.iter().map(|&(x, y)| pt(x, y)).collect(), pen);
        };
        let outline = |x, y, w, h| {
            p.rect_stroke(
                Rect::from_min_size(pt(x, y), vec2(w, h) * scale),
                2,
                pen,
                StrokeKind::Middle,
            );
        };
        match self {
            Self::Folder => line(&[
                (3., 5.),
                (10., 5.),
                (12., 8.),
                (21., 8.),
                (21., 19.),
                (3., 19.),
                (3., 5.),
            ]),
            Self::Server => {
                for y in [3., 14.] {
                    outline(3., y, 18., 7.);
                    p.circle_filled(pt(7., y + 3.5), scale, ink);
                    line(&[(11., y + 3.5), (17., y + 3.5)]);
                }
            }
            Self::Prompt => {
                outline(3., 4., 18., 16.);
                line(&[(7., 9.), (10., 12.), (7., 15.)]);
                line(&[(12., 15.), (17., 15.)]);
            }
            Self::Laptop => {
                outline(5., 3., 14., 14.);
                line(&[(5., 17.), (2., 21.), (22., 21.), (19., 17.)]);
            }
            Self::History => {
                let arc = (0..30)
                    .map(|i| {
                        let a = 3.2 + i as f32 * 0.18;
                        pt(12. + 9. * a.cos(), 12. + 9. * a.sin())
                    })
                    .collect();
                p.line(arc, pen);
                line(&[(3., 5.), (3., 12.), (9., 12.)]);
                line(&[(12., 6.), (12., 12.), (17., 15.)]);
            }
            Self::Search => {
                p.circle_stroke(pt(10., 10.), 7. * scale, pen);
                line(&[(15., 15.), (21., 21.)]);
            }
            Self::Chevron => line(&[(9., 5.), (16., 12.), (9., 19.)]),
            Self::Pencil => line(&[
                (4., 16.),
                (16., 4.),
                (20., 8.),
                (8., 20.),
                (3., 21.),
                (4., 16.),
                (8., 20.),
            ]),
        }
    }
}

fn action(ui: &Ui, rect: Rect, id: egui::Id, label: &str) -> Response {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    response
}

fn text(p: &Painter, bounds: Rect, value: &str, size: f32, ink: Color32) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(value.into(), FontId::proportional(size), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(bounds.width().max(1.));
    let galley = p.layout_job(job);
    p.galley(
        bounds.left_center() - vec2(0., galley.size().y / 2.),
        galley,
        ink,
    );
}

fn tile(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_space(vec2(ui.available_width(), height)).1
}

fn card_grid(ui: &mut Ui, colors: &Ink) -> Option<Kind> {
    let choices = [
        (Kind::Local, Icon::Folder, "Local folder"),
        (Kind::Ssh, Icon::Server, "SSH connection"),
        (Kind::Custom, Icon::Prompt, "Custom command"),
    ];
    let mut picked = None;
    let stacked = ui.available_width() < 396.;
    let area = tile(ui, if stacked { 151. } else { 83. });
    for (i, (kind, icon, label)) in choices.into_iter().enumerate() {
        let rect = if stacked {
            Rect::from_min_size(area.min + vec2(0., i as f32 * 52.), vec2(area.width(), 47.))
        } else {
            let w = (area.width() - 20.) / 3.;
            Rect::from_min_size(area.min + vec2(i as f32 * (w + 10.), 0.), vec2(w, 83.))
        };
        let r = action(ui, rect, ui.scope_id().with(label), label);
        let hover = r.hovered() || r.has_focus();
        let p = ui.painter();
        p.rect(
            rect,
            7,
            if hover { colors.tint } else { colors.card },
            (1., if hover { colors.accent } else { colors.line }),
            StrokeKind::Inside,
        );
        icon.draw(
            p,
            if stacked {
                rect.left_center() + vec2(25., 0.)
            } else {
                rect.center() - vec2(0., 14.)
            },
            23.,
            if hover { colors.accent } else { colors.muted },
        );
        p.text(
            rect.center() + vec2(0., if stacked { 0. } else { 16. }),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(if rect.width() < 142. { 12. } else { 14. }),
            colors.text,
        );
        if r.clicked() {
            picked = Some(kind);
        }
    }
    picked
}

fn restore(ui: &mut Ui, colors: &Ink, previous: &[(Bookmark, Option<String>)]) -> bool {
    let eligible = previous
        .iter()
        .filter(|(entry, token)| {
            matches!(entry.kind, Kind::Local | Kind::Ssh | Kind::Vitrine)
                && token.as_deref().is_some_and(|s| {
                    s.len() == 32
                        && s.bytes().all(|c| c.is_ascii_hexdigit())
                        && s.bytes().any(|c| c != b'0')
                })
        })
        .collect::<Vec<_>>();
    if eligible.is_empty() {
        return false;
    }
    let count = eligible.len();
    let hosts = eligible
        .iter()
        .map(|(b, _)| (b.kind as u8, b.destination()))
        .collect::<std::collections::HashSet<_>>()
        .len();
    let caption = format!(
        "{count} workspace{}  ·  {hosts} environment{}",
        if count == 1 { "" } else { "s" },
        if hosts == 1 { "" } else { "s" }
    );
    let rect = tile(ui, 71.);
    let r = action(
        ui,
        rect,
        ui.scope_id().with("restore"),
        "Restore last session",
    )
    .on_hover_text("Restore verified workspaces. Open shells and custom commands manually.");
    let p = ui.painter();
    p.rect(
        rect,
        9,
        colors.tint,
        (
            1.,
            if r.hovered() || r.has_focus() {
                colors.accent
            } else {
                colors.selected
            },
        ),
        StrokeKind::Inside,
    );
    Icon::History.draw(p, rect.left_center() + vec2(27., 0.), 23., colors.accent);
    Icon::Chevron.draw(p, rect.right_center() - vec2(26., 0.), 18., colors.accent);
    let bounds = rect.shrink2(vec2(51., 0.));
    text(
        p,
        bounds.translate(vec2(0., -9.)),
        "Restore last session",
        14.,
        colors.text,
    );
    text(
        p,
        bounds.translate(vec2(0., 10.)),
        &caption,
        12.,
        colors.muted,
    );
    ui.add_space(12.);
    r.clicked()
}

enum Pick {
    Terminal,
    Open,
    Edit,
    Remove,
    None,
}

fn project(
    ui: &mut Ui,
    colors: &Ink,
    b: &Bookmark,
    state: Option<&str>,
    selected: bool,
    editable: bool,
) -> Pick {
    let rect = tile(ui, 64.);
    let id = ui.scope_id().with((b.kind as u8, &b.host, &b.directory));
    let mut target = rect;
    let removable = editable && state.is_none();
    let terminal = removable && b.kind != Kind::Custom && rect.width() >= 350.;
    if editable {
        target.max.x -= if terminal {
            106.
        } else if removable {
            72.
        } else {
            38.
        };
    }
    let r = action(
        ui,
        target,
        id,
        &format!("Open {} on {}", b.name, b.destination()),
    );
    let detail = [b.destination(), &b.directory]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
    let p = ui.painter();
    if selected || r.hovered() || r.has_focus() {
        p.rect_filled(rect, 7, colors.tint);
    }
    let status_width = if state.is_some() && target.width() > 400. {
        142.
    } else {
        0.
    };
    let bounds = Rect::from_min_max(
        target.min + vec2(40., 0.),
        target.max - vec2(31. + status_width, 0.),
    );
    Icon::for_kind(b.kind).draw(p, rect.left_center() + vec2(16., 0.), 20., colors.accent);
    text(
        p,
        bounds.translate(vec2(0., -9.)),
        &b.name,
        14.,
        colors.text,
    );
    text(
        p,
        bounds.translate(vec2(0., 10.)),
        &detail,
        12.,
        colors.muted,
    );
    if let Some(label) = state
        && status_width > 0.
    {
        let area = Rect::from_min_max(
            pos2(bounds.right() + 10., rect.top()),
            target.max - vec2(24., 0.),
        );
        text(p, area, label, 12., colors.muted);
    }
    Icon::Chevron.draw(p, target.right_center() - vec2(14., 0.), 16., colors.accent);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], (1., colors.line));
    let tip = if let Some(label) = state {
        format!("{detail}\n{label}")
    } else {
        detail
    };
    if r.on_hover_text(tip).clicked() {
        return Pick::Open;
    }
    if editable {
        if removable && chrome::remove_button(ui, rect.right_center() - vec2(17., 0.), b) {
            return Pick::Remove;
        }
        if terminal {
            let at = rect.right_center() - vec2(51., 0.);
            let tip = format!("Open terminal on {}", b.machine_key().1);
            let resp = action(
                ui,
                Rect::from_center_size(at, vec2(32., 32.)),
                id.with("terminal"),
                &tip,
            )
            .on_hover_text(tip);
            Icon::Prompt.draw(
                p,
                at,
                16.,
                if resp.hovered() {
                    colors.accent
                } else {
                    colors.muted
                },
            );
            if resp.clicked() {
                return Pick::Terminal;
            }
        }
        let edit = Rect::from_center_size(target.right_center() + vec2(21., 0.), vec2(32., 32.));
        let button = action(ui, edit, id.with("edit"), &format!("Edit {}", b.name))
            .on_hover_text("Edit bookmark");
        let ink = if button.hovered() || button.has_focus() {
            colors.accent
        } else {
            colors.muted
        };
        Icon::Pencil.draw(p, edit.center(), 16., ink);
        if button.clicked() {
            return Pick::Edit;
        }
    }
    Pick::None
}

impl Desktop {
    fn new_connection(&mut self, kind: Kind) {
        if matches!(kind, Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand) {
            self.edit_machine(None);
            self.draft.kind = kind;
        } else {
            self.edit(kind, None);
        }
    }

    pub(super) fn launcher(&mut self, ui: &mut Ui) {
        let search = self.page == Page::Search;
        let colors = Ink::new(ui.visuals().dark_mode);
        let width = ui.available_width().min(if search { 650. } else { 544. });
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.y = 0.;
            if search {
                ui.add_space(24.);
                self.switcher(ui, &colors);
                return;
            }
            let content = 358.
                + self.library.bookmarks.len().max(1) as f32 * 64.
                + if self.previous.is_empty() { 0. } else { 83. };
            ui.add_space(((ui.clip_rect().height() - content) * 0.4).clamp(12., 115.));
            let (logo, _) = ui.allocate_exact_size(vec2(56., 56.), Sense::hover());
            ui.painter().image(
                self.mark.id(),
                logo.expand(6.),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            ui.add_space(14.);
            ui.label(
                RichText::new("Welcome to Cellix")
                    .strong()
                    .size(24.)
                    .color(colors.text),
            );
            ui.add_space(8.);
            ui.label(
                RichText::new("Where your projects and agents live.")
                    .size(14.)
                    .color(colors.muted),
            );
            ui.add_space(23.);
            if self.running_sessions(ui) {
                return;
            }
            if restore(ui, &colors, &self.previous) {
                self.restore();
                return;
            }
            if let Some(kind) = card_grid(ui, &colors) {
                if kind == Kind::Local {
                    self.add_workspace(None);
                } else {
                    self.new_connection(kind);
                }
                return;
            }
            ui.add_space(17.);
            let bar = tile(ui, 28.);
            ui.painter().text(
                bar.left_center(),
                Align2::LEFT_CENTER,
                "BOOKMARKS",
                FontId::proportional(11.),
                colors.muted,
            );
            if self.library.bookmarks.is_empty() {
                ui.add_space(16.);
                ui.label(
                    RichText::new("Save a project to open it here next time.")
                        .size(13.)
                        .color(colors.muted),
                );
                ui.add_space(16.);
            }
            for (i, b) in self.library.bookmarks.iter().enumerate() {
                match project(ui, &colors, b, None, false, true) {
                    Pick::Terminal => {
                        self.open_terminal(b.clone());
                        return;
                    }
                    Pick::Open => {
                        self.open(b.clone(), None);
                        return;
                    }
                    Pick::Edit => {
                        self.edit(b.kind, Some(i));
                        return;
                    }
                    Pick::Remove => self.removing = Some(b.clone()),
                    Pick::None => {}
                }
            }
            ui.add_space(14.);
            self.launch_links(ui, &colors);
        });
    }

    fn launch_links(&mut self, ui: &mut Ui, colors: &Ink) {
        let links = [
            (Kind::Shell, "Open normal terminal", Icon::Prompt),
            (Kind::Vitrine, "Vitrine", Icon::Laptop),
            (Kind::RemoteCommand, "Linux connector", Icon::Server),
        ];
        let cols = if ui.available_width() >= 410. { 3 } else { 1 };
        let row = tile(ui, if cols == 3 { 34. } else { 102. });
        let mut x = row.center().x - 205.;
        for (i, (kind, name, icon)) in links.into_iter().enumerate() {
            let w = [175., 95., 140.][i];
            let rect = if cols == 3 {
                let r = Rect::from_min_size(pos2(x, row.top()), vec2(w, 34.));
                x += w;
                r
            } else {
                Rect::from_min_size(row.min + vec2(0., 34. * i as f32), vec2(row.width(), 34.))
            };
            let r = action(ui, rect, ui.scope_id().with(name), name);
            let ink = if r.hovered() || r.has_focus() {
                colors.accent
            } else {
                colors.muted
            };
            let galley = ui
                .painter()
                .layout_no_wrap(name.into(), FontId::proportional(13.), ink);
            let start = rect.center() - vec2((galley.size().x + 23.) * 0.5, 0.);
            icon.draw(ui.painter(), start + vec2(8., 0.), 16., ink);
            ui.painter()
                .galley(start + vec2(23., -galley.size().y * 0.5), galley, ink);
            if r.clicked() {
                if kind == Kind::Shell {
                    self.open_terminal(Bookmark {
                        space: self.space.clone(),
                        ..Default::default()
                    });
                } else if kind == Kind::Local {
                    self.add_workspace(None);
                } else {
                    self.new_connection(kind);
                }
                return;
            }
        }
        if !self.tabs.is_empty() && ui.button("Back").clicked() {
            self.back();
        }
    }

    fn switcher(&mut self, ui: &mut Ui, colors: &Ink) {
        let scope = self.machine.clone();
        if let Some(machine) = &scope {
            ui.heading("All workspaces");
            ui.add_space(6.);
            ui.weak(self.library.machine_label(machine));
            if let Some(i) = self.library.machine_index(machine) {
                match self.remote.status(ui, machine) {
                    remote_sessions::Action::Edit => {
                        self.edit_machine(Some(i));
                        return;
                    }
                    remote_sessions::Action::Home => {
                        let mut home = machine.clone();
                        home.directory = "~".into();
                        home.name = machines::folder_name(&home);
                        self.open(home, None);
                        return;
                    }
                    remote_sessions::Action::Refresh => self.refresh_machine(machine, ui.ctx()),
                    remote_sessions::Action::None => {}
                }
            }
        } else {
            ui.heading("Switch workspace");
        }
        let included = |b: &Bookmark| {
            scope
                .as_ref()
                .is_none_or(|m| b.machine_key() == m.machine_key())
        };
        ui.add_space(14.);
        let width = ui.available_width();
        let id = ui.scope_id().with((
            "switcher-selection",
            scope.as_ref().map(Bookmark::machine_key),
        ));
        let mut cursor = ui
            .ctx()
            .data_mut(|data| data.get_temp::<usize>(id).unwrap_or_default());
        let (up, down, enter) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::ArrowUp),
                input.consume_key(Modifiers::NONE, Key::ArrowDown),
                input.consume_key(Modifiers::NONE, Key::Enter),
            )
        });
        let mut go = None;
        let mut terminal = None;

        Frame::new()
            .fill(colors.card)
            .stroke((1., colors.line))
            .corner_radius(12)
            .inner_margin(9)
            .show(ui, |ui| {
                ui.set_width((width - 20.).max(40.));
                let bar = tile(ui, 39.);
                Icon::Search.draw(
                    ui.painter(),
                    bar.left_center() + vec2(15., 0.),
                    20.,
                    colors.muted,
                );
                let input = ui.place(
                    Rect::from_min_max(bar.min + vec2(34., 0.), bar.max - vec2(50., 0.)),
                    crate::style::single_line(&mut self.query)
                        .frame(Frame::NONE)
                        .font(FontId::proportional(15.))
                        .hint_text(RichText::new("Find workspace or machine…").size(15.))
                        .desired_width(f32::INFINITY),
                );
                if input.changed() {
                    cursor = 0;
                }
                // Not under a dialog, such as Add workspace's folder field,
                // whose typing would otherwise land here and be dropped.
                if ui.is_enabled() {
                    input.request_focus();
                }
                if action(
                    ui,
                    Rect::from_center_size(bar.right_center() - vec2(23., 0.), vec2(44., 30.)),
                    id.with("esc"),
                    "Back",
                )
                .clicked()
                {
                    self.back();
                }
                ui.painter().text(
                    bar.right_center() - vec2(23., 0.),
                    Align2::CENTER_CENTER,
                    "ESC",
                    FontId::proportional(11.),
                    colors.muted,
                );
                let mut list = Vec::new();
                let matches = |b: &Bookmark| {
                    b.matches(&self.query)
                        || self
                            .library
                            .machine_label(b)
                            .to_lowercase()
                            .contains(&self.query.to_lowercase())
                };
                for tab in &self.tabs {
                    if included(&tab.entry) && matches(&tab.entry) {
                        list.push((&tab.entry, Some(tab.client.status()), None));
                    }
                }
                for (i, b) in self.library.bookmarks.iter().enumerate() {
                    if !included(b) || !matches(b) {
                        continue;
                    }
                    if let Some(open) = list.iter_mut().find(|(entry, _, _)| entry.same_target(b)) {
                        open.2 = Some(i);
                    } else {
                        list.push((b, None, Some(i)));
                    }
                }
                let running = self.running_entries();
                for b in &running {
                    if !included(b) || !matches(b) {
                        continue;
                    }
                    if let Some((_, status, _)) =
                        list.iter_mut().find(|(entry, _, _)| entry.same_target(b))
                    {
                        status.get_or_insert_with(|| "Running".to_string());
                    } else {
                        list.push((b, Some("Running".to_string()), None));
                    }
                }
                if scope.is_some() {
                    for b in self
                        .recents
                        .iter()
                        .chain(self.previous.iter().map(|(entry, _)| entry))
                    {
                        if included(b)
                            && !(b.kind == Kind::Local && self.library.hidden_local(&b.directory))
                            && b.matches(&self.query)
                            && !list.iter().any(|(e, _, _)| e.same_target(b))
                        {
                            list.push((b, Some("Recent".into()), None));
                        }
                    }
                }
                let count = list.len();
                if count == 0 {
                    ui.add_space(18.);
                    ui.weak("No matching workspaces or bookmarks.");
                    ui.add_space(18.);
                } else {
                    cursor = cursor.min(count - 1);
                    if down {
                        cursor = (cursor + 1) % count;
                    }
                    if up {
                        cursor = (cursor + count - 1) % count;
                    }
                }
                for (i, (b, state, edit)) in list.into_iter().enumerate() {
                    let top = ui.cursor().min;
                    let pick =
                        project(ui, colors, b, state.as_deref(), cursor == i, edit.is_some());
                    if cursor == i && (up || down) {
                        ui.scroll_to_rect(Rect::from_min_size(top, vec2(1., 64.)), None);
                    }
                    match pick {
                        Pick::Terminal => terminal = Some(b.clone()),
                        Pick::Edit => go = Some((b.clone(), edit)),
                        Pick::Open => go = Some((b.clone(), None)),
                        Pick::None if enter && i == cursor => go = Some((b.clone(), None)),
                        Pick::Remove => self.removing = Some(b.clone()),
                        Pick::None => {}
                    }
                }
                ui.add_space(10.);
                ui.weak("↑ ↓  Navigate      Enter  Open      Esc  Back");
                ui.add_space(4.);
            });
        ui.ctx().data_mut(|data| data.insert_temp(id, cursor));
        if let Some(machine) = terminal {
            self.open_terminal(machine);
            return;
        }
        if let Some((b, index)) = go {
            if index.is_some() {
                self.edit(b.kind, index);
            } else if let Some(i) = self.tabs.iter().position(|tab| tab.entry.same_target(&b)) {
                self.select(i);
            } else {
                self.open(b, None);
            }
            return;
        }
        ui.add_space(20.);
        if let Some(machine) = scope {
            let folder = machine.kind != Kind::Custom;
            let size = vec2(158., 34.);
            let buttons = if folder {
                size.x * 2. + ui.spacing().item_spacing.x
            } else {
                size.x
            };
            ui.allocate_ui_with_layout(
                vec2(buttons, size.y),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    if ui
                        .add(egui::Button::new("Open terminal").min_size(size))
                        .clicked()
                    {
                        self.open_terminal(machine.clone());
                    }
                    if folder
                        && ui
                            .add(egui::Button::new("+  Add workspace").min_size(size))
                            .clicked()
                    {
                        self.add_workspace(Some(machine.clone()));
                    }
                },
            );
            self.running_servers(ui, colors, &machine, width);
            return;
        }
        if let Some(kind) = card_grid(ui, colors) {
            if kind == Kind::Local {
                self.add_workspace(None);
            } else {
                self.new_connection(kind);
            }
        }
        ui.add_space(8.);
        self.launch_links(ui, colors);
    }
}

/// `folder`, then `rest`, on one line `width` wide: the folder cut from its start where the
/// line is too long ("…/dev/orchard  ·  1 window"), so its own name stays.
fn folder_then(p: &Painter, folder: &str, rest: &str, width: f32, size: f32) -> String {
    let line = |folder: &str| {
        [folder, rest]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ")
    };
    let wide = |s: &str| {
        p.layout_no_wrap(s.into(), FontId::proportional(size), Color32::WHITE)
            .size()
            .x
    };
    let whole = line(folder);
    if wide(&whole) <= width {
        return whole;
    }
    let name_at = folder.trim_end_matches('/').rfind('/').unwrap_or(0);
    // Whole parts of the path go first, then what's left is cut at the end as any line is.
    let mut cut = folder
        .char_indices()
        .map(|(i, _)| i)
        .filter(|&i| folder[i..].starts_with('/'));
    cut.find_map(|i| {
        let shorter = line(&format!("…{}", &folder[i..]));
        (i > 0 && (wide(&shorter) <= width || i >= name_at)).then_some(shorter)
    })
    .unwrap_or(whole)
}

/// A press on a server's row: Stop's first press asking, Cancel, or what to do now.
enum Press {
    Ask(servers::Server),
    Cancel,
    Do(servers::Server, servers::Act),
}

impl Desktop {
    /// The machine's workspace servers, each with what it costs and Restart and Stop (#107):
    /// closing a window lets a workspace go on, and this is where it's stopped. Stop asks
    /// once, in its row, where it would end agents or close windows.
    fn running_servers(&mut self, ui: &mut Ui, colors: &Ink, machine: &Bookmark, width: f32) {
        if matches!(machine.kind, Kind::Shell | Kind::Custom) {
            return;
        }
        let ctx = ui.ctx().clone();
        let listing = self.servers.poll(machine, &ctx);
        if listing.rows.is_empty() && listing.error.is_none() {
            return;
        }
        let mut pressed = None;
        ui.add_space(14.);
        ui.allocate_ui_with_layout(
            vec2(width, 20.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new("Running servers")
                        .size(13.)
                        .color(colors.muted),
                );
            },
        );
        ui.add_space(8.);
        Frame::new()
            .fill(colors.card)
            .stroke((1., colors.line))
            .corner_radius(12)
            .inner_margin(9)
            .show(ui, |ui| {
                ui.set_width((width - 20.).max(40.));
                let count = listing.rows.len();
                for (i, server) in listing.rows.iter().enumerate() {
                    let rect = tile(ui, 64.);
                    let id = ui.scope_id().with(("server", &server.folder));
                    let acting = (listing.acting.as_ref())
                        .filter(|(folder, _)| *folder == server.folder)
                        .map(|(_, act)| *act);
                    let confirming = (listing.confirming.as_ref())
                        .is_some_and(|asked| server.same_stop(asked));
                    // A listing that failed leaves rows that may no longer be so: nothing is
                    // done to them until they're listed again.
                    let stale = listing.stale;
                    // Two buttons at the right, and what it costs before them.
                    let buttons = Rect::from_min_max(pos2(rect.right() - 176., rect.top()), rect.max);
                    let usage_width = if rect.width() > 520. { 132. } else { 0. };
                    let words = Rect::from_min_max(
                        rect.min + vec2(40., 0.),
                        pos2(buttons.left() - usage_width - 12., rect.bottom()),
                    );
                    let p = ui.painter();
                    Icon::Folder.draw(p, rect.left_center() + vec2(16., 0.), 20., colors.accent);
                    text(p, words.translate(vec2(0., -9.)), server.name(), 14., colors.text);
                    let red = if ui.visuals().dark_mode {
                        Color32::from_rgb(255, 154, 146)
                    } else {
                        Color32::from_rgb(166, 44, 47)
                    };
                    // The folder first, cut from its start so its own name stays: it's what
                    // tells two servers apart, and stays while a Stop is asked.
                    let detail =
                        folder_then(p, &server.folder, &server.detail(), words.width(), 12.);
                    text(p, words.translate(vec2(0., 10.)), &detail, 12., colors.muted);
                    if usage_width > 0. {
                        let usage = Rect::from_min_max(
                            pos2(words.right() + 12., rect.top()),
                            pos2(buttons.left() - 12., rect.bottom()),
                        );
                        text(p, usage, &server.usage(), 12., colors.muted);
                    }
                    // What a Stop ends, all of it and wrapped, never cut, with its folder whole
                    // (Codex's recheck of #107, 12).
                    if confirming && let Some(ends) = server.stop_ends() {
                        // Close under its row's words, to read as the row's own.
                        ui.add_space(-8.);
                        ui.horizontal(|ui| {
                            ui.add_space(40.);
                            let words = format!("Stop {}? {ends}", server.folder);
                            let words = RichText::new(words).size(12.).color(red);
                            ui.add(egui::Label::new(words).wrap());
                        });
                        ui.add_space(12.);
                    }
                    if i + 1 < count {
                        let y = ui.cursor().top();
                        let ends = [pos2(rect.left(), y), pos2(rect.right(), y)];
                        ui.painter().line_segment(ends, (1., colors.line));
                    }
                    let mut buttons_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(buttons.shrink2(vec2(6., 14.)))
                            .layout(egui::Layout::right_to_left(egui::Align::Center))
                            .id_salt(id),
                    );
                    let ui = &mut buttons_ui;
                    ui.spacing_mut().item_spacing.x = 8.;
                    let size = vec2(76., 30.);
                    if let Some(act) = acting {
                        ui.label(RichText::new(act.doing()).size(12.).color(colors.muted));
                        ui.spinner();
                        continue;
                    }
                    let stop_label = if confirming { "Stop" } else { "Stop…" };
                    let stop = egui::Button::new(stop_label).min_size(size);
                    let stop = if confirming {
                        egui::Button::new(RichText::new("Stop").color(ui.visuals().window_fill))
                            .fill(red)
                            .min_size(size)
                    } else {
                        stop
                    };
                    // Only one whose server names what a stop ends is stopped from here.
                    let named = server.token().is_some();
                    let tip = if named {
                        format!("Stop the workspace server of {}", server.folder)
                    } else {
                        "This server's Cellix can't say what stopping it would end: restart it, \
                         then stop it"
                            .to_string()
                    };
                    let stop = ui.add_enabled(!stale && named, stop);
                    let stop = stop.on_hover_text(&tip).on_disabled_hover_text(&tip);
                    if stop.clicked() {
                        // A first press says what it would end, where it would end something.
                        pressed = Some(match server.stop_ends() {
                            Some(_) if !confirming => Press::Ask(server.clone()),
                            _ => Press::Do(server.clone(), servers::Act::Stop),
                        });
                    }
                    if confirming {
                        if ui.add(egui::Button::new("Cancel").min_size(size)).clicked() {
                            pressed = Some(Press::Cancel);
                        }
                    } else {
                        let tip = "Start it again from the Cellix installed now, keeping unsaved edits and running agents. One running in Cellix itself can't be kept: it says so, and nothing restarts";
                        if ui
                            .add_enabled(!stale, egui::Button::new("Restart").min_size(size))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            pressed = Some(Press::Do(server.clone(), servers::Act::Restart));
                        }
                    }
                }
                if let Some(error) = &listing.error {
                    ui.add_space(8.);
                    ui.label(RichText::new(error).size(12.).color(colors.muted));
                    ui.add_space(4.);
                }
            });
        // Air under the card where the page scrolls to its end.
        ui.add_space(24.);
        match pressed {
            None => {}
            Some(Press::Ask(server)) => self.servers.poll(machine, &ctx).confirming = Some(server),
            Some(Press::Cancel) => self.servers.poll(machine, &ctx).confirming = None,
            Some(Press::Do(server, act)) => self.servers.act(machine, &server, act, &ctx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput, Shape};

    #[test]
    fn switcher_centers_the_hint_and_query_on_the_escape_button() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
        app.page = Page::Search;
        for query in ["", "west-remote"] {
            app.query = query.into();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 720.))),
                focused: true,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.launcher(ui));
            out.textures_delta.clear();
            let center = |label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos.y + t.galley.rect.center().y)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            let text = if query.is_empty() {
                "Find workspace or machine…"
            } else {
                query
            };
            let offset = center(text) - center("ESC");
            assert!(offset.abs() <= 1., "{text} is offset by {offset} points");
        }
    }

    #[test]
    fn switcher_uses_arrow_keys_and_enter_to_choose_a_workspace() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
        for name in ["Personal", "Research"] {
            app.open(
                Bookmark {
                    name: name.into(),
                    space: name.into(),
                    kind: Kind::Ssh,
                    host: name.to_lowercase(),
                    directory: "~".into(),
                    ..Default::default()
                },
                Some("invalid".into()),
            );
        }
        app.page = Page::Search;
        let mut frame = |key| {
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640., 720.))),
                focused: true,
                ..Default::default()
            };
            if let Some(key) = key {
                input.events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            let mut out = ctx.run_ui(input, |ui| app.launcher(ui));
            out.textures_delta.clear();
            out
        };
        let first = frame(None);
        assert!(
            first.shapes.iter().any(
                |s| matches!(&s.shape, Shape::Text(t) if t.galley.text().contains("Research"))
            )
        );
        let _ = frame(Some(Key::ArrowDown));
        let _ = frame(Some(Key::Enter));
        assert_eq!(app.space, "Research");
        assert!(app.page == Page::Session);
        assert_eq!(app.tabs[app.current].entry.name, "Research");
    }
}
