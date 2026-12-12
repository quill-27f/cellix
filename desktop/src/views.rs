use super::*;
impl Desktop {
    pub(super) fn page_content(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Home | Page::Search => self.launcher(ui),
            Page::Edit => self.editor(ui),
            Page::Settings => self.settings(ui),
            Page::Notifications => self.notifications(ui),
            Page::Compass => self.compass(ui),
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
                    self.split = None;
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
}
