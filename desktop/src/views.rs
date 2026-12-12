use super::*;
use egui::{Button, RichText, ScrollArea, TextEdit};

impl Desktop {
    pub(super) fn chrome(&mut self, ui: &mut Ui) {
        egui::Panel::top("navigation")
            .resizable(false)
            .min_size(40.)
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Spaces").clicked() {
                        self.library.sidebar_hidden = !self.library.sidebar_hidden;
                    }
                    if ui.button("+ Open").clicked() {
                        self.page = Page::Home;
                    }
                    if ui.button("Search").clicked() {
                        self.query.clear();
                        self.page = Page::Search;
                    }
                    let count = self.alert_count();
                    let name = if count == 0 {
                        "Notifications".to_string()
                    } else {
                        format!("Notifications · {count}")
                    };
                    if ui
                        .selectable_label(self.page == Page::Notifications, name)
                        .clicked()
                    {
                        self.page = Page::Notifications;
                    }
                    if ui.button("Settings").clicked() {
                        self.page = Page::Settings;
                    }
                    ui.separator();
                    for i in 0..self.tabs.len() {
                        let b = &self.tabs[i].entry;
                        if ui
                            .selectable_label(
                                i == self.current && self.page == Page::Session,
                                &b.name,
                            )
                            .on_hover_text(format!(
                                "{} / {}\n{}",
                                b.space,
                                b.destination(),
                                b.directory
                            ))
                            .clicked()
                        {
                            self.select(i);
                        }
                    }
                });
            });
        if !self.library.sidebar_hidden && ui.available_width() > 760. {
            egui::Panel::left("spaces")
                .default_size(210.)
                .resizable(true)
                .show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(12.);
                        ui.strong("SPACES");
                        for (i, s) in self.library.spaces.clone().into_iter().enumerate() {
                            let n = self.tabs.iter().filter(|t| t.entry.space == s).count();
                            if ui
                                .selectable_label(
                                    s == self.space,
                                    format!("{}   {s}    ·    {n}", i + 1),
                                )
                                .clicked()
                            {
                                self.choose_space(s);
                            }
                        }
                        ui.add_space(14.);
                        ui.strong("WORKSPACES");
                        for i in 0..self.tabs.len() {
                            let tab = &self.tabs[i];
                            if tab.entry.space != self.space {
                                continue;
                            }
                            let text = format!(
                                "{}\n{}  ·  {}",
                                tab.entry.name,
                                tab.entry.destination(),
                                tab.client.label()
                            );
                            if ui
                                .add_sized(
                                    [ui.available_width(), 48.],
                                    Button::new(text).selected(i == self.current),
                                )
                                .clicked()
                            {
                                self.select(i);
                            }
                        }
                        ui.separator();
                        for entry in self.library.bookmarks.clone() {
                            if entry.space == self.space
                                && !self.tabs.iter().any(|t| t.entry.same_target(&entry))
                                && ui
                                    .button(&entry.name)
                                    .on_hover_text(entry.destination())
                                    .clicked()
                            {
                                self.open(entry, None);
                            }
                        }
                        if ui.button("+ New Space").clicked() {
                            self.page = Page::Settings;
                        }
                    });
                });
        }
        if self.page == Page::Session {
            egui::Panel::bottom("session-actions")
                .resizable(false)
                .min_size(40.)
                .show(ui, |ui| {
                    let tab = &mut self.tabs[self.current];
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(tab.entry.destination());
                        if ui
                            .button(tab.active().label())
                            .on_hover_text("Connection details")
                            .clicked()
                        {
                            self.page = Page::Diagnostics;
                        }
                        if matches!(
                            tab.entry.kind,
                            Kind::Local | Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand
                        ) && ui
                            .button(if tab.in_shell { "Cellix" } else { "Terminal" })
                            .clicked()
                        {
                            tab.toggle_shell();
                        }
                        if ui.button("Copy").clicked() {
                            tab.active().copy(ui.ctx());
                        }
                        if ui.button("Paste").clicked() {
                            tab.active().paste(ui.ctx());
                        }
                        if ui
                            .button("Focus")
                            .on_hover_text("Return with Command/Ctrl + Shift + F")
                            .clicked()
                        {
                            self.focus = true;
                        }
                        if ui.button("Close").clicked() {
                            self.page = Page::Close;
                        }
                    });
                });
        }
    }

    pub(super) fn page_content(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Home | Page::Search => self.launcher(ui),
            Page::Edit => self.editor(ui),
            Page::Settings => self.settings(ui),
            Page::Notifications => self.notifications(ui),
            Page::Diagnostics => {
                ui.heading("Connection details");
                let tab = &mut self.tabs[self.current];
                ui.label(format!(
                    "{}  /  {}",
                    tab.entry.name,
                    tab.entry.destination()
                ));
                ui.monospace(tab.active().diagnostics());
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Retry").clicked() {
                        if !tab.in_shell {
                            tab.disconnected = false;
                        }
                        tab.active().retry();
                        self.page = Page::Session;
                    }
                    if ui.button("Disconnect").clicked() {
                        if !tab.in_shell {
                            tab.disconnected = true;
                        }
                        tab.active().disconnect();
                    }
                    if ui.button("Back").clicked() {
                        self.page = Page::Session;
                    }
                });
            }
            Page::Close => {
                ui.heading(format!("Close {}?", self.tabs[self.current].entry.name));
                ui.label("The attached terminals will close. Ordinary shell jobs may stop.");
                if ui.button("Close tab").clicked() {
                    let mut tab = self.tabs.remove(self.current);
                    tab.client.disconnect();
                    if let Some(mut shell) = tab.shell.take() {
                        shell.disconnect();
                    }
                    self.current = self.current.min(self.tabs.len().saturating_sub(1));
                    if !self.tabs.is_empty() {
                        self.select(self.current);
                    }
                    self.back();
                }
                if ui.button("Cancel").clicked() {
                    self.back();
                }
            }
            Page::Delete => {
                ui.heading("Remove this bookmark?");
                ui.label(&self.draft.name);
                if ui.button("Remove bookmark").clicked() {
                    self.library.bookmarks.remove(self.editing.take().unwrap());
                    self.page = Page::Home;
                }
                if ui.button("Cancel").clicked() {
                    self.page = Page::Edit;
                }
            }
            Page::Session => {}
        }
    }

    fn launcher(&mut self, ui: &mut Ui) {
        let search = self.page == Page::Search;
        ui.label(
            RichText::new(format!("CELLIX    /    {}", self.space))
                .small()
                .strong(),
        );
        ui.add_space(6.);
        ui.heading(if search {
            "Switch workspace"
        } else {
            "Where do you want to work?"
        });
        ui.add_space(8.);
        if search {
            let input = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text("Name, host, Space or folder")
                    .desired_width(f32::INFINITY),
            );
            input.request_focus();
            if ui.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(i) = self
                    .tabs
                    .iter()
                    .position(|tab| tab.entry.matches(&self.query))
                {
                    self.select(i);
                    return;
                }
                if let Some(entry) = self
                    .library
                    .bookmarks
                    .iter()
                    .find(|b| b.matches(&self.query))
                    .cloned()
                {
                    self.open(entry, None);
                    return;
                }
            }
            for i in 0..self.tabs.len() {
                let tab = &self.tabs[i];
                if tab.entry.matches(&self.query)
                    && ui
                        .button(format!(
                            "{}   /   {}   ·   {}",
                            tab.entry.space,
                            tab.entry.name,
                            tab.client.label()
                        ))
                        .clicked()
                {
                    self.select(i);
                }
            }
        } else if !self.previous.is_empty() {
            if ui.button("Restore verified workspaces").clicked() {
                self.restore();
            }
            ui.weak("Shell and custom commands must be opened manually.");
        }
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                (Kind::Local, "Local folder"),
                (Kind::Ssh, "SSH connection"),
                (Kind::Vitrine, "Vitrine"),
                (Kind::RemoteCommand, "Linux connector"),
                (Kind::Custom, "Custom command"),
                (Kind::Shell, "Terminal"),
            ] {
                if ui.button(label).clicked() {
                    self.edit(kind, None);
                }
            }
        });
        ui.add_space(14.);
        ui.strong("Bookmarks");
        ui.separator();
        let mut count = 0;
        for (i, entry) in self.library.bookmarks.clone().into_iter().enumerate() {
            if search && !entry.matches(&self.query) {
                continue;
            }
            count += 1;
            ui.horizontal_wrapped(|ui| {
                if ui.button(&entry.name).clicked() {
                    self.open(entry.clone(), None);
                }
                ui.label(format!("{}   /   {}", entry.space, entry.destination()));
                if ui.small_button("Edit").clicked() {
                    self.edit(entry.kind, Some(i));
                }
            });
            if !entry.directory.is_empty() {
                ui.weak(entry.directory);
            }
            ui.separator();
        }
        if count == 0 {
            ui.weak(if search {
                "No matching bookmarks."
            } else {
                "Save a project to open it here next time."
            });
        }
        if (search || !self.tabs.is_empty()) && ui.button("Back").clicked() {
            self.back();
        }
    }

    fn editor(&mut self, ui: &mut Ui) {
        let draft = &mut self.draft;
        ui.heading(match draft.kind {
            Kind::Ssh => "SSH connection",
            Kind::Local => "Local workspace",
            Kind::Shell => "Ordinary terminal",
            Kind::Vitrine => "Vitrine Linux workspace",
            Kind::RemoteCommand => "Linux connector",
            Kind::Custom => "Custom command",
        });
        ui.label("Display name");
        ui.text_edit_singleline(&mut draft.name);
        ui.horizontal_wrapped(|ui| {
            ui.label("Space");
            for s in &self.library.spaces {
                ui.selectable_value(&mut draft.space, s.clone(), s);
            }
        });
        match draft.kind {
            Kind::Ssh => {
                ui.label("Host or SSH config alias");
                ui.text_edit_singleline(&mut draft.host);
                ui.weak(
                    "Uses your system SSH configuration. Enter credentials only in the SSH prompt.",
                );
            }
            Kind::Vitrine => {
                ui.label("Running machine name or .utm path");
                ui.text_edit_singleline(&mut draft.host);
                ui.weak(
                    "Uses Vitrine SSH and its guest account. The Linux guest needs an SSH server.",
                );
            }
            Kind::Custom | Kind::RemoteCommand => {
                ui.label("Executable or wrapper script");
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut draft.host);
                    if ui.button("Choose file").clicked()
                        && let Some(file) = rfd::FileDialog::new().pick_file()
                    {
                        draft.host = file.display().to_string();
                    }
                });
                if draft.kind == Kind::RemoteCommand {
                    ui.weak("Choose a trusted connector that opens a Linux PTY and runs its first argument as a remote shell command. For an interactive login prompt, use Custom command.");
                } else {
                    ui.weak("Only open trusted programs. Use a wrapper for arguments. No credentials are saved by this form.");
                }
            }
            _ => {}
        }
        if matches!(draft.kind, Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand) {
            ui.weak(format!("On Linux, Cellix installs version {} in your home folder if needed. Your system installation stays unchanged.", env!("CARGO_PKG_VERSION")));
        }
        if draft.kind != Kind::Custom {
            ui.label("Folder");
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut draft.directory);
                if matches!(draft.kind, Kind::Local | Kind::Shell)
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
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Open").clicked() {
                self.open(self.draft.clone(), None);
            }
            if ui.button("Save bookmark").clicked() {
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
            if self.editing.is_some() && ui.button("Remove").clicked() {
                self.page = Page::Delete;
            }
            if ui.button("Cancel").clicked() {
                self.back();
            }
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.heading("Appearance");
        let previous = self.library.theme;
        ui.horizontal(|ui| {
            for (theme, label) in [
                (Theme::Auto, "System"),
                (Theme::Dark, "Dark"),
                (Theme::Light, "Light"),
            ] {
                ui.selectable_value(&mut self.library.theme, theme, label);
            }
        });
        if previous != self.library.theme {
            self.appearance(ui.ctx());
        }
        ui.weak("The desktop controls the theme for embedded Cellix sessions.");
        ui.add(
            egui::Slider::new(self.library.font.get_or_insert(15.), 10.0..=32.0)
                .text("Terminal font size"),
        );
        ui.checkbox(
            &mut self.library.restore,
            "Restore verified workspaces on launch",
        );
        ui.separator();
        ui.checkbox(
            &mut self.library.notify,
            "System notifications for agent activity",
        );
        ui.separator();
        ui.heading("Desktop updates");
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
        ui.weak(self.updates.status());
        ui.heading("Spaces");
        ui.horizontal_wrapped(|ui| {
            ui.text_edit_singleline(&mut self.new_space);
            let name = self.new_space.trim().to_owned();
            if ui
                .add_enabled(
                    !name.is_empty() && !self.library.spaces.contains(&name),
                    Button::new("Add Space"),
                )
                .clicked()
            {
                self.library.spaces.push(name.clone());
                self.new_space.clear();
                self.choose_space(name);
            }
        });
        for s in self.library.spaces.clone() {
            ui.horizontal(|ui| {
                ui.label(&s);
                let unused = !self.tabs.iter().any(|t| t.entry.space == s)
                    && !self.library.bookmarks.iter().any(|b| b.space == s);
                if unused
                    && self.library.spaces.len() > 1
                    && ui.small_button("Remove empty Space").clicked()
                {
                    self.library.spaces.retain(|name| name != &s);
                    if self.space == s {
                        self.space = self.library.spaces[0].clone();
                    }
                }
            });
        }
        ui.separator();
        ui.weak(
            "Command / Ctrl+Shift    K  Search     B  Sidebar     1–9  Spaces     Shift F  Focus",
        );
        ui.weak("Ctrl + \u{0060}    Toggle workspace terminal");
        if ui.button("Done").clicked() {
            self.back();
        }
    }
}
