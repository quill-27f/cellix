use super::*;
use egui::{Button, Frame, Label, RichText, Stroke, vec2};

fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(ui.visuals().window_fill)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(10)
        .inner_margin(18)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8., 7.);
            ui.spacing_mut().interact_size.y = 30.;
            ui.label(RichText::new(title).size(18.).strong());
            ui.add_space(5.);
            body(ui);
        });
}
fn caption(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(12.).weak());
}
fn field(ui: &mut Ui, title: &str) {
    ui.add_space(4.);
    ui.label(RichText::new(title).size(12.).strong());
}
fn input(ui: &mut Ui, value: &mut String, hint: &str, reserve: f32) {
    ui.add(
        crate::style::single_line(value)
            .hint_text(hint)
            .margin(egui::Margin::symmetric(9, 7))
            .desired_width((ui.available_width() - reserve).max(40.)),
    );
}
fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        Button::new(RichText::new(label).color(ui.visuals().panel_fill).strong())
            .fill(ui.visuals().hyperlink_color)
            .stroke(Stroke::NONE),
    )
    .clicked()
}

fn connection_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Local => "Local workspace",
        Kind::Shell => "Local terminal",
        Kind::Ssh => "Standard SSH",
        Kind::Vitrine => "Vitrine",
        Kind::Custom => "Custom command",
        Kind::RemoteCommand => "Linux connector",
    }
}

fn health_row(ui: &mut Ui, entry: &Bookmark, status: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(24., 32.), egui::Sense::hover());
        let p = ui.painter();
        let ink = Stroke::new(1.4, ui.visuals().weak_text_color());
        if matches!(entry.kind, Kind::Local | Kind::Shell) {
            p.rect_stroke(
                egui::Rect::from_center_size(r.center(), vec2(18., 13.)),
                2,
                ink,
                egui::StrokeKind::Inside,
            );
            p.hline(r.x_range(), r.center().y + 8., ink);
        } else {
            for dy in [-4., 4.] {
                let center = r.center() + vec2(0., dy);
                p.rect_stroke(
                    egui::Rect::from_center_size(center, vec2(18., 7.)),
                    2,
                    ink,
                    egui::StrokeKind::Inside,
                );
                p.circle_filled(center - vec2(5., 0.), 1., ink.color);
            }
        }
        let width = ui.available_width();
        ui.allocate_ui(vec2(width * 0.55, 32.), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                let title = if entry.name.trim().is_empty() {
                    connection_name(entry.kind)
                } else {
                    &entry.name
                };
                ui.add(Label::new(RichText::new(title).strong()).truncate())
                    .on_hover_text(title);
                ui.add(
                    Label::new(
                        RichText::new(if entry.name.trim().is_empty() {
                            entry.destination()
                        } else {
                            connection_name(entry.kind)
                        })
                        .weak()
                        .size(12.),
                    )
                    .truncate(),
                );
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(Label::new(RichText::new(status).size(12.).color(color)).truncate())
                .on_hover_text(status);
        });
    });
    ui.separator();
}

impl Desktop {
    fn panels(&mut self, ui: &mut Ui, left: fn(&mut Self, &mut Ui), right: fn(&mut Self, &mut Ui)) {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(16., 16.);
            if ui.available_width() >= 644. {
                ui.columns(2, |cols| {
                    left(self, &mut cols[0]);
                    right(self, &mut cols[1]);
                });
            } else {
                left(self, ui);
                right(self, ui);
            }
        });
    }
    pub(super) fn editor(&mut self, ui: &mut Ui) {
        if self.machine_form.is_some() {
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width().min(520.));
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    self.machine_editor_form(ui)
                });
            });
        } else {
            self.panels(ui, Self::connection_form, Self::connection_health);
        }
    }
    fn connection_form(&mut self, ui: &mut Ui) {
        card(ui, "Connection settings", |ui| {
            if self.editing.is_none() {
                let mut kind = self.draft.kind;
                let (base, other, label) = match kind {
                    Kind::Local | Kind::Shell => {
                        (Kind::Local, Kind::Shell, "Open a terminal without Cellix")
                    }
                    Kind::Ssh | Kind::Vitrine => {
                        (Kind::Ssh, Kind::Vitrine, "Connect through Vitrine")
                    }
                    Kind::Custom | Kind::RemoteCommand => (
                        Kind::Custom,
                        Kind::RemoteCommand,
                        "Use as a Linux connector",
                    ),
                };
                Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .corner_radius(8)
                    .inner_margin(4)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            let width = (ui.available_width() - 6.) / 3.;
                            for (value, text) in [
                                (Kind::Local, "Local"),
                                (Kind::Ssh, "SSH"),
                                (Kind::Custom, "Custom"),
                            ] {
                                let selected = base == value;
                                let button = Button::new(text)
                                    .selected(selected)
                                    .min_size(vec2(width, 28.));
                                if ui.add(button).clicked() && !selected {
                                    kind = value;
                                }
                            }
                        });
                    });
                let mut alternative = kind == other;
                if ui.checkbox(&mut alternative, label).changed() {
                    kind = if alternative { other } else { base };
                }
                if self.draft.kind != kind {
                    let previous = std::mem::take(&mut self.draft);
                    self.edit(kind, None);
                    self.draft.name = previous.name;
                    self.draft.space = previous.space;
                    self.error.clear();
                }
            } else {
                caption(ui, connection_name(self.draft.kind));
            }
            let draft = &mut self.draft;
            if self.naming_bookmark {
                field(ui, "Bookmark name");
                input(ui, &mut draft.name, "Folder name", 0.);
            }
            let local = matches!(draft.kind, Kind::Local | Kind::Shell);
            match draft.kind {
                Kind::Ssh => {
                    field(ui, "SSH host or alias");
                    input(ui, &mut draft.host, "user@host or SSH config alias", 0.);
                    caption(
                        ui,
                        "Enter the host or a configured alias. You can also use user@host.",
                    );
                }
                Kind::Vitrine => {
                    field(ui, "Running machine name or .utm path");
                    input(ui, &mut draft.host, "Machine name", 0.);
                    caption(
                        ui,
                        "Use ~ for your home folder. The console uses your guest account.",
                    );
                }
                Kind::Custom | Kind::RemoteCommand => {
                    field(ui, "Executable or wrapper script");
                    ui.horizontal(|ui| {
                        input(ui, &mut draft.host, "Path to program", 110.);
                        if ui.button("Choose file").clicked()
                            && let Some(file) = rfd::FileDialog::new().pick_file()
                        {
                            draft.host = file.display().to_string();
                        }
                    });
                    caption(
                        ui,
                        if draft.kind == Kind::RemoteCommand {
                            "Choose a trusted connector that opens a Linux PTY and runs its first argument as a remote shell command. For interactive login, use Custom without this option."
                        } else {
                            "Only open trusted programs. Use a wrapper for arguments and keep credentials out of this form."
                        },
                    );
                }
                _ => {}
            }
            if matches!(draft.kind, Kind::Ssh | Kind::Vitrine) {
                self.login.show(ui, draft);
            }
            if draft.kind != Kind::Custom {
                field(ui, if local { "Folder" } else { "Remote folder" });
                ui.horizontal(|ui| {
                    input(
                        ui,
                        &mut draft.directory,
                        "Folder",
                        if local { 84. } else { 0. },
                    );
                    if local
                        && ui.button("Browse").clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        if draft.name.is_empty() {
                            draft.name = dir
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                        }
                        draft.directory = dir.display().to_string();
                    }
                });
            }
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                let guest = self.draft.kind == Kind::Vitrine;
                if primary(ui, if guest { "Open workspace" } else { "Open" }) {
                    if guest && self.draft.directory.trim().is_empty() {
                        self.draft.directory = "~".into();
                    }
                    let mut b = self.draft.clone();
                    if self.editing.is_none() {
                        b.name = machines::folder_name(&b);
                    }
                    self.open(b, None);
                    return;
                }
                if matches!(
                    self.draft.kind,
                    Kind::Ssh | Kind::RemoteCommand | Kind::Vitrine
                ) && ui
                    .button(if guest {
                        "Open console"
                    } else {
                        "Open terminal"
                    })
                    .clicked()
                {
                    self.open_terminal(self.draft.clone());
                    return;
                }
                if ui.button("Save bookmark").clicked() {
                    if !self.naming_bookmark {
                        self.naming_bookmark = true;
                        self.draft.name = machines::folder_name(&self.draft);
                        return;
                    }
                    if guest && self.draft.directory.trim().is_empty() {
                        self.draft.directory = "~".into();
                    }
                    match self
                        .draft
                        .validate()
                        .and_then(|_| self.library.remember(self.draft.clone(), self.editing))
                    {
                        Ok(()) => {
                            for tab in &mut self.tabs {
                                if tab.entry.same_target(&self.draft) {
                                    tab.entry = self.draft.clone();
                                }
                            }
                            self.space = self.draft.space.clone();
                            self.page = Page::Home;
                            self.error.clear();
                        }
                        Err(e) => self.error = e,
                    }
                }
                if ui.button("Cancel").clicked() {
                    self.back();
                }
                if let Some(saved) = self.editing.and_then(|i| self.library.bookmarks.get(i))
                    && ui.button("Remove workspace…").clicked()
                {
                    self.removing = Some(saved.clone());
                }
            });
        });
    }
    fn connection_health(&mut self, ui: &mut Ui) {
        card(ui, "Connection health", |ui| {
            let muted = ui.visuals().weak_text_color();
            let dark = ui.visuals().dark_mode;
            let good = if dark {
                Color32::from_rgb(125, 215, 173)
            } else {
                Color32::from_rgb(17, 117, 77)
            };
            let matching = self.tabs.iter().find(|t| t.entry.same_target(&self.draft));
            if matching.is_none() {
                health_row(ui, &self.draft, "Not open", muted);
            }
            for t in &self.tabs {
                health_row(
                    ui,
                    &t.entry,
                    &t.client.label(),
                    if t.client.live() {
                        good
                    } else {
                        ui.visuals().warn_fg_color
                    },
                );
            }
            for (i, b) in self.library.bookmarks.iter().enumerate() {
                if self.editing != Some(i) && !self.tabs.iter().any(|t| t.entry.same_target(b)) {
                    health_row(ui, b, "Saved", muted);
                }
            }
            if let Some(t) = matching {
                field(ui, "Recent events · UTC");
                let log = t.client.diagnostics();
                let events: Vec<_> = log.lines().skip(1).collect();
                for line in events.iter().skip(events.len().saturating_sub(5)) {
                    let mut parts = line.splitn(3, ' ');
                    if let (Some(s), Some(_), Some(event)) =
                        (parts.next(), parts.next(), parts.next())
                        && let Ok(time) = s.parse::<u64>()
                    {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{:02}:{:02}:{:02}",
                                    time / 3600 % 24,
                                    time / 60 % 60,
                                    time % 60
                                ))
                                .monospace()
                                .weak()
                                .size(11.),
                            );
                            ui.label(event);
                        });
                    }
                }
            }
            match self.draft.kind {
                Kind::Ssh | Kind::Vitrine => {
                    field(ui, "Connection resilience");
                    let mut interval = self.draft.keepalive_seconds();
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Keepalive interval");
                        if ui
                            .add(
                                egui::DragValue::new(&mut interval)
                                    .range(5..=60)
                                    .suffix(" seconds"),
                            )
                            .changed()
                        {
                            self.draft.keepalive = Some(interval);
                        }
                    });
                    caption(
                        ui,
                        format!(
                            "About {} seconds to detect an unresponsive session after 3 missed replies. Applies on next open.",
                            interval * 3
                        ),
                    );
                    caption(
                        ui,
                        "Cellix retries temporary failures and checks the workspace identity before reattaching. Changes to a host key need your review.",
                    );
                }
                Kind::RemoteCommand | Kind::Custom => caption(
                    ui,
                    "Custom programs require a manual restart. Cellix never replays input after a disconnect.",
                ),
                Kind::Local | Kind::Shell => caption(
                    ui,
                    "Open a connection to see its current status here. Saved bookmarks are available across launches.",
                ),
            }
            if matches!(
                self.draft.kind,
                Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand
            ) {
                ui.add_space(6.);
                Frame::new().inner_margin(12).corner_radius(7).fill(ui.visuals().selection.bg_fill).show(ui,|ui|{
                    ui.label(RichText::new(concat!("On Linux, Cellix installs version ",env!("CARGO_PKG_VERSION")," in your home folder if needed. Your system installation stays unchanged.")).size(12.));
                });
            }
        });
    }
    pub(super) fn settings(&mut self, ui: &mut Ui) {
        use cellix_wire::SettingsScope;
        let connected = self
            .tabs
            .get(self.current)
            .is_some_and(|tab| tab.client.scoped_settings());
        ui.horizontal_wrapped(|ui| {
            let _ = ui.selectable_label(true, SettingsScope::Window.label());
            for scope in [SettingsScope::Workspace, SettingsScope::Machine] {
                let button = Button::selectable(false, scope.label());
                if ui.add_enabled(connected, button).clicked()
                    && self.tabs[self.current].client.open_scope(scope)
                {
                    self.tabs[self.current].shell_focus = false;
                    self.back();
                }
            }
            if !connected {
                caption(
                    ui,
                    "Open a workspace on a compatible server for shared settings.",
                );
            }
        });
        ui.add_space(8.);
        self.panels(ui, Self::display_options, Self::shortcuts_and_updates);
        ui.add_space(12.);
        if primary(ui, "Done") {
            self.back();
        }
    }

    fn display_options(&mut self, ui: &mut Ui) {
        card(ui, "Appearance", |ui| {
            let previous = self.library.theme;
            ui.columns(3, |columns| {
                for (col, (theme, name)) in columns.iter_mut().zip([
                    (Theme::Auto, "System"),
                    (Theme::Dark, "Dark"),
                    (Theme::Light, "Light"),
                ]) {
                    let selected = self.library.theme == theme;
                    let response = col.add(
                        Button::new(name)
                            .min_size(vec2(col.available_width(), 32.))
                            .selected(selected),
                    );
                    if response.clicked() {
                        self.library.theme = theme;
                    }
                }
            });
            if previous != self.library.theme {
                self.appearance(ui.ctx());
            }
            let appearance = &mut self.library.appearance;
            field(ui, "Font family");
            let font = &mut appearance.font;
            let previous = font.family.clone();
            egui::ComboBox::from_id_salt("code_family")
                .selected_text(&font.family)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for name in cellix_render::typeface::families() {
                        ui.selectable_value(&mut font.family, name.clone(), name);
                    }
                });
            if font.family != previous {
                crate::style::fonts_for(ui.ctx(), font.resolved());
            }
            if !font.family.eq_ignore_ascii_case(font.resolved()) {
                caption(ui, format!("Unavailable here. Using {}.", font.resolved()));
            }
            field(ui, "Font size");
            ui.scope(|ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 78.).max(80.);
                ui.visuals_mut().widgets.inactive.bg_fill =
                    ui.visuals().widgets.noninteractive.bg_stroke.color;
                ui.add(
                    egui::Slider::new(&mut font.points, 10..=32)
                        .suffix(" pt")
                        .trailing_fill(true),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Interface size");
                egui::ComboBox::from_id_salt("interface_size")
                    .selected_text(format!("{}%", appearance.interface_size))
                    .width(75.)
                    .show_ui(ui, |ui| {
                        for n in cellix_render::typeface::INTERFACE_SIZES {
                            ui.selectable_value(&mut appearance.interface_size, n, format!("{n}%"));
                        }
                    });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Row height");
                for (value, label) in [(1., "Compact"), (1.2, "Comfortable"), (1.4, "Airy")] {
                    ui.selectable_value(&mut appearance.rows_tall, value, label);
                }
            });
            ui.checkbox(&mut appearance.smooth, "Smooth scrolling");
            ui.checkbox(&mut appearance.motion, "Motion");
            ui.checkbox(&mut appearance.cursor_blink, "Cursor blinking");
            ui.separator();
            #[cfg(unix)]
            {
                let mut direct = !self.library.terminal_workspaces;
                if ui.checkbox(&mut direct, "Draw Cellix directly").changed() {
                    self.library.terminal_workspaces = !direct;
                }
                caption(ui, "Applies when you next open a workspace.");
            }
            ui.checkbox(
                &mut self.library.restore,
                "Restore verified workspaces on launch",
            );
            ui.checkbox(
                &mut self.library.notify,
                "System notifications for agent activity",
            );
        });
    }
    fn shortcuts_and_updates(&mut self, ui: &mut Ui) {
        card(ui, "Keyboard shortcuts", |ui| {
            let modifier = if ui.ctx().os().is_mac() {
                "Cmd"
            } else {
                "Ctrl + Shift"
            };
            for (action, key) in [
                ("Search", "K"),
                ("Toggle sidebar", "B"),
                ("Switch workspace", "1–9"),
                ("Focus workspace", "Shift + F"),
                ("Toggle terminal", "Ctrl + `"),
            ] {
                let shortcut = match key {
                    "Ctrl + `" => key.to_owned(),
                    "Shift + F" => format!(
                        "{} + {key}",
                        if ui.ctx().os().is_mac() {
                            "Cmd"
                        } else {
                            "Ctrl"
                        }
                    ),
                    _ => format!("{modifier} + {key}"),
                };
                ui.horizontal(|ui| {
                    ui.label(action);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        Frame::new()
                            .fill(ui.visuals().panel_fill)
                            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                            .corner_radius(5)
                            .inner_margin(5)
                            .show(ui, |ui| {
                                ui.label(RichText::new(shortcut).monospace().size(11.5));
                            });
                    });
                });
            }
        });
        card(ui, "Desktop updates", |ui| {
            let mut automatic = !self.library.disable_updates;
            if ui
                .checkbox(&mut automatic, "Automatically update on launch")
                .changed()
            {
                self.library.disable_updates = !automatic;
                if automatic {
                    self.updates.check();
                } else {
                    self.updates.cancel();
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(concat!("Cellix ", env!("CARGO_PKG_VERSION")));
                if ui
                    .add_enabled(!self.updates.busy(), Button::new("Check and install"))
                    .clicked()
                {
                    self.updates.check();
                }
            });
            caption(ui, self.updates.status());
        });
    }
}

#[test]
fn desktop_profile_reflows_and_switches_type_without_reusing_the_host() {
    use egui::{Event, PointerButton, RawInput, Rect, Shape, pos2};
    let temp = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(temp.path().join("settings.json"), &ctx).unwrap();
    app.edit(Kind::Ssh, None);
    app.draft.name = "Orchard".into();
    app.draft.host = "orchard.example".into();
    let mut draw = |width, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 1800.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.editor(ui));
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let wide = draw(900., vec![]);
    assert_eq!(wide["Connection settings"].y, wide["Connection health"].y);
    let narrow = draw(360., vec![]);
    assert!(narrow["Connection health"].y > narrow["Save bookmark"].y);
    assert!(
        narrow.values().all(|p| p.x >= 0. && p.x <= 360.),
        "{narrow:?}"
    );
    let pos = narrow["Custom"];
    for pressed in [true, false] {
        draw(
            360.,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.draft.kind, Kind::Custom);
    assert!(app.draft.host.is_empty());
    assert_eq!(app.draft.name, "Orchard");
}

impl Desktop {
    fn machine_editor_form(&mut self, ui: &mut Ui) {
        let Some(form) = self.machine_form else {
            return;
        };
        let new = matches!(form, machines::Form::New);
        card(
            ui,
            if new {
                "New machine"
            } else {
                "Machine settings"
            },
            |ui| {
                if new {
                    ui.horizontal_wrapped(|ui| {
                        for (kind, label) in [
                            (Kind::Ssh, "SSH"),
                            (Kind::Vitrine, "Vitrine"),
                            (Kind::RemoteCommand, "Linux connector"),
                        ] {
                            if ui
                                .selectable_label(self.draft.kind == kind, label)
                                .clicked()
                                && self.draft.kind != kind
                            {
                                self.draft.kind = kind;
                                self.draft.host.clear();
                                self.login = Default::default();
                                self.error.clear();
                            }
                        }
                    });
                }
                let (label, hint) = match self.draft.kind {
                    Kind::Ssh => ("SSH destination", "user@host or SSH config alias"),
                    Kind::Vitrine => ("Vitrine guest", "Guest name or .utm path"),
                    _ => ("Linux connector", "Absolute path to a trusted executable"),
                };
                field(ui, label);
                if new {
                    input(ui, &mut self.draft.host, hint, 0.);
                } else {
                    ui.label(&self.draft.host);
                }
                field(ui, "Machine name · optional");
                input(ui, &mut self.draft.name, "Use the destination", 0.);
                if matches!(self.draft.kind, Kind::Ssh | Kind::Vitrine) {
                    self.login.show(ui, &self.draft);
                } else {
                    caption(
                        ui,
                        "Choose a trusted program that opens a remote Linux PTY and executes its first argument.",
                    );
                }
                ui.add_space(4.);
                caption(
                    ui,
                    if self.draft.kind == Kind::Vitrine {
                        "Use + to sign in and choose a folder on the guest."
                    } else {
                        "Cellix checks the installation and lists running workspaces."
                    },
                );
                ui.add_space(6.);
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, if new { "Add machine" } else { "Save changes" }) {
                        if let Err(e) = self.save_machine(ui.ctx()) {
                            self.error = e;
                        }
                    } else if ui.button("Cancel").clicked() {
                        self.back();
                    }
                });
                if let machines::Form::Saved(i) = form {
                    ui.separator();
                    ui.collapsing("Remove machine…",|ui| {
                    ui.weak("This forgets the connection. Saved workspaces and open sessions stay available.");
                    if ui.button("Remove machine").clicked(){self.forget_machine(i);}
                });
                }
            },
        );
    }
}

#[test]
fn adding_a_machine_saves_only_the_connection_and_uses_folder_names_for_projects() {
    use egui::{Event, PointerButton, RawInput, Rect, Shape, pos2};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("settings.json");
    let ctx = Context::default();
    let mut app = Desktop::load(path.clone(), &ctx).unwrap();
    app.remote.offline = true;
    app.edit_machine(None);
    app.draft.kind = Kind::Vitrine;
    app.draft.name = "Workstation".into();
    app.draft.host = "Linux".into();
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(460., 700.))),
                events,
                ..Default::default()
            },
            |ui| app.editor(ui),
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<std::collections::HashMap<_, _>>()
    };
    let labels = draw(vec![]);
    for label in [
        "Bookmark name",
        "Remote folder",
        "Open workspace",
        "Open console",
    ] {
        assert!(!labels.contains_key(label));
    }
    for label in [
        "Vitrine console",
        "Username",
        "Password",
        "Save in Keychain",
        "SSH fallback",
    ] {
        assert!(labels.contains_key(label), "missing {label}");
    }
    assert_eq!(labels["Username"].y, labels["Password"].y);
    assert!(!labels.contains_key("SSH password"));
    let pos = labels["Add machine"];
    draw(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        draw(vec![Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }
    assert!(app.tabs.is_empty() && app.library.bookmarks.is_empty());
    assert!(app.page == Page::Search);
    let restored = Library::load(&path).unwrap();
    assert!(restored.tabs.is_empty() && restored.bookmarks.is_empty());
    let mut b = restored.machines[0].entry(&app.space);
    assert_eq!(b.host, "Linux");
    b.directory = "~/dev/orchard".into();
    b.name = machines::folder_name(&b);
    assert_eq!(restored.machine_label(&b), "Workstation");
    assert_eq!(b.name, "orchard");
    app.edit_machine(None);
    app.draft = b;
    assert!(app.save_machine(&ctx).is_err());
    app.forget_machine(0);
    assert!(Library::load(&path).unwrap().machines.is_empty());
}
