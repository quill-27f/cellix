use super::*;
use egui::{Button, Frame, Label, Modal, RichText, ScrollArea, vec2};
use recovery::State;

impl Desktop {
    pub(super) fn page_content(&mut self, ui: &mut Ui) {
        match self.page {
            Page::Home | Page::Search => self.launcher(ui),
            Page::Edit => self.editor(ui),
            Page::Settings => self.settings(ui),
            Page::Notifications => self.notifications(ui),
            Page::Compass => self.compass(ui),
            Page::Machine => self.machine_page(ui),
            Page::Close | Page::Diagnostics => {} // Drawn over the active session.
            Page::Session => {}
        }
    }
}

impl Desktop {
    pub(super) fn removal_dialog(&mut self, ctx: &Context) {
        let Some(entry) = &self.removing else { return };
        let id = egui::Id::unique("remove-workspace");
        let answer = Modal::new(id)
            .area(Modal::default_area(id).fade_in(!cfg!(feature = "visual")))
            .frame(Frame::popup(&ctx.global_style()).corner_radius(14).inner_margin(22))
            .backdrop_color(Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                ui.set_width((ctx.content_rect().width() - 76.).clamp(200.,420.));
                ui.spacing_mut().interact_size.y = 32.;
                ui.spacing_mut().item_spacing = vec2(9., 10.);
                ui.heading("Remove workspace?");
                ui.strong(&entry.name);
                ui.weak(format!("{}  ·  {}", entry.destination(), entry.directory));
                ui.label("This removes the workspace from Desktop. Files and running sessions stay intact.");
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let remove = RichText::new("Remove").color(ui.visuals().error_fg_color);
                    if ui.button(remove).clicked() {
                        Some(true)
                    } else if ui.button("Cancel").clicked() {
                        Some(false)
                    } else {
                        None
                    }
                }).inner
            });
        let dismissed = answer.should_close();
        if dismissed || answer.inner.is_some() {
            let entry = self.removing.take().unwrap();
            if !dismissed && answer.inner == Some(true) {
                self.remove_workspace(&entry);
            }
            if self.page == Page::Session
                && let Some(tab) = self.tabs.get_mut(self.current)
            {
                tab.active().focus_on_entry(true);
            }
        }
    }

    fn remove_workspace(&mut self, entry: &Bookmark) {
        let Some(index) = self
            .library
            .bookmarks
            .iter()
            .position(|b| b.same_target(entry))
        else {
            return;
        };
        let mut next = self.library.clone();
        next.forget(entry);
        if let Err(e) = next.save(&self.path) {
            self.error = format!("Could not remove workspace. {e}");
            return;
        }
        self.saved = next.clone();
        self.library = next;
        self.previous.retain(|(b, _)| !b.same_target(entry));
        self.recents.retain(|b| !b.same_target(entry));
        if let Some(i) = self.editing {
            if i == index {
                self.editing = None;
                if self.page == Page::Edit {
                    self.back();
                }
            } else if i > index {
                self.editing = Some(i - 1);
            }
        }
    }

    pub(super) fn restart_dialog(&mut self, ctx: &Context) {
        let Some(update) = self.updates.prompt() else {
            return;
        };
        let id = egui::Id::unique("restart-after-update");
        let answer = Modal::new(id)
            .area(Modal::default_area(id).fade_in(!cfg!(feature = "visual")))
            .frame(
                Frame::popup(&ctx.global_style())
                    .corner_radius(14)
                    .inner_margin(21),
            )
            .backdrop_color(Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                ui.set_width(416.);
                // The close dialogs' measures: buttons as tall, and a hairline over them.
                ui.spacing_mut().interact_size.y = 32.;
                ui.spacing_mut().item_spacing = vec2(9., 10.);
                ui.heading("Restart Cellix Desktop?");
                ui.add_space(4.);
                ui.label(format!("{update} is installed."));
                let blocked = self.tabs.iter().any(|t| {
                    t.client
                        .client_state()
                        .is_some_and(|s| s.has_jobs && !s.can_keep)
                });
                if blocked {
                    ui.label("Some jobs can’t keep running through a restart. Finish them first.");
                } else if !self.tabs.is_empty() {
                    ui.label("Workspaces reopen automatically. Agents keep running.");
                }
                if self
                    .tabs
                    .iter()
                    .any(|t| t.shell.is_some() || standalone(&t.entry))
                {
                    ui.label("Separate terminals will close. Shell jobs may stop.");
                }
                ui.add_space(4.);
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = RichText::new("Restart Now").color(ui.visuals().window_fill);
                    if ui
                        .add_enabled(
                            !blocked,
                            Button::new(label).fill(ui.visuals().hyperlink_color),
                        )
                        .clicked()
                    {
                        Some(true)
                    } else if ui.button("Later").clicked() {
                        Some(false)
                    } else {
                        None
                    }
                })
                .inner
            });
        if answer.should_close() || answer.inner.is_some() {
            self.updates.later();
            if answer.inner == Some(true) {
                self.restart_now(ctx);
            }
        }
    }

    /// Asks before ending a workspace server that doesn't answer, saying what that loses and
    /// what keeps running (#116).
    pub(super) fn hung_dialog(&mut self, ctx: &Context) {
        // The first waiting; each has its own, so an answer goes to the question it was given.
        let Some(hung) = self.hung.first().cloned() else {
            return;
        };
        let id = egui::Id::unique(("restart-hung-server", hung.id));
        let answer = Modal::new(id)
            .area(Modal::default_area(id).fade_in(!cfg!(feature = "visual")))
            .frame(
                Frame::popup(&ctx.global_style())
                    .corner_radius(14)
                    .inner_margin(21),
            )
            .backdrop_color(Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                ui.set_width(416.);
                if hung.ending {
                    ui.heading(format!("Restart {}’s server?", hung.entry.name));
                    ui.add_space(4.);
                } else {
                    ui.heading("Workspace server isn’t answering");
                    ui.add_space(4.);
                    ui.label(format!(
                        "{}’s server isn’t answering, so it can only be ended by force.",
                        hung.entry.name
                    ));
                }
                ui.label(&hung.ends);
                ui.add_space(12.);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Destructive, as Remove is; Cancel is the default, which Return gives.
                    let words = if hung.ending {
                        "Restart Anyway"
                    } else {
                        "End and Restart"
                    };
                    let end = RichText::new(words).color(ui.visuals().error_fg_color);
                    let cancel = RichText::new("Cancel").color(ui.visuals().window_fill);
                    let returned =
                        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    if ui.button(end).clicked() {
                        Some(true)
                    } else if ui
                        .add(Button::new(cancel).fill(ui.visuals().hyperlink_color))
                        .clicked()
                        || returned
                    {
                        Some(false)
                    } else {
                        None
                    }
                })
                .inner
            });
        if answer.should_close() || answer.inner.is_some() {
            self.answer_hung(hung.id, answer.inner == Some(true));
        }
    }

    pub(super) fn session_dialog(&mut self, ctx: &Context) {
        if self.tabs.get(self.current).is_none() {
            self.back();
            return;
        }
        let close = self.page == Page::Close;
        // A window lets its workspaces go on, asking nothing, unless it's the last one on a
        // workspace with something running (#107).
        if close && !self.close_asks() {
            self.confirm_close(ctx, true);
            return;
        }
        let size = ctx.content_rect().size();
        let frame = Frame::popup(&ctx.global_style())
            .corner_radius(14)
            .inner_margin(22);
        let question = close.then(|| self.close_question());
        let id = egui::Id::unique(("session-dialog", self.current, close, self.closing.scope));
        let answer = Modal::new(id)
            .area(Modal::default_area(id).fade_in(!cfg!(feature = "visual")))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                if close {
                    self.close_controls(ui, size)
                } else {
                    session_controls(ui, &mut self.tabs[self.current], size, id)
                }
            });
        let action = if answer.should_close() {
            DialogAction::Back
        } else {
            answer.inner
        };
        // A press answers the question drawn before it; one this update changed is drawn as it
        // is now and asked again (Codex's fourth look at #107, 4).
        let seen = question.is_none_or(|question| self.answers_what_was_seen(question));
        match action {
            DialogAction::None => return,
            DialogAction::Close | DialogAction::Keep if !seen => {
                ctx.request_repaint();
                return;
            }
            DialogAction::Close | DialogAction::Keep => {
                self.confirm_close(ctx, matches!(action, DialogAction::Keep));
                return;
            }
            DialogAction::RestartServer => {
                let i = self.current;
                self.back();
                self.restart_workspace_server(i, None);
                return;
            }
            DialogAction::Retry | DialogAction::Reopen | DialogAction::Disconnect => {
                let tab = &mut self.tabs[self.current];
                let disconnect = matches!(action, DialogAction::Disconnect);
                if !(tab.in_shell && tab.shell_focus) {
                    tab.disconnected = disconnect;
                }
                if disconnect {
                    tab.active().disconnect();
                    return;
                }
                if matches!(action, DialogAction::Reopen) {
                    self.running.forget_runtime(tab.active().identity());
                    tab.active().reopen_folder();
                } else {
                    tab.active().retry();
                }
            }
            DialogAction::Back => {
                self.closing.scope = Default::default();
                self.closing.seen = None;
                self.closing.refused = None;
            }
        }
        self.select(self.current);
    }
}

impl Desktop {
    fn close_controls(&self, ui: &mut Ui, size: egui::Vec2) -> DialogAction {
        use closing::Scope;
        ui.set_width((size.x - 76.).clamp(200., 420.));
        ui.spacing_mut().interact_size.y = 32.;
        ui.spacing_mut().item_spacing = vec2(9., 10.);
        let tabs: Vec<_> = self.closing_tabs().collect();
        let states: Vec<_> = tabs
            .iter()
            .filter(|t| t.client.live())
            .filter_map(|t| t.client.client_state())
            .collect();
        let jobs = states.iter().any(|s| s.has_jobs);
        // Sessions held by their hosts outlive Desktop even when nothing is busy.
        let keep =
            states.iter().any(|s| s.can_keep) && states.iter().all(|s| !s.has_jobs || s.can_keep);
        let current = &self.tabs[self.current].entry;
        let (title, label) = match self.closing.scope {
            Scope::Workspace => ("Close workspace?", "Close workspace"),
            Scope::Machine => ("Close machine workspaces?", "Close workspaces"),
            // As macOS names it, under a title that already says what quits.
            Scope::Window => ("Quit Cellix Desktop?", "Quit"),
        };
        ui.heading(title);
        let detail = match self.closing.scope {
            Scope::Workspace => format!("{}   ·   {}", current.name, current.destination()),
            Scope::Machine => format!("{}   ·   {} open", current.machine_key().1, tabs.len()),
            Scope::Window => format!("{} open across all machines", tabs.len()),
        };
        ui.add(Label::new(RichText::new(&detail).weak()).truncate())
            .on_hover_text(detail);
        // Asked again, after its server let a Stop go: why, before anything else.
        if let Some(why) = &self.closing.refused {
            ui.label(RichText::new(why).color(ui.visuals().warn_fg_color));
        }
        // What Stop ends, by workspace: every program by name, whole and one to a line, what
        // the Stop sent stands for. Where it's shown, it lists the workspaces too.
        // What it may not reach is named apart: its end is promised to nobody (#347).
        let ending: Vec<(&Tab, Vec<&str>, &[cellix_wire::MayRunOn])> = (tabs.iter())
            .map(|t| {
                let live = t.client.live();
                let mut ends: Vec<&str> = (t.client.stop_shown().into_iter())
                    .filter(|_| live)
                    .flat_map(|(_, ends)| ends.iter().map(String::as_str))
                    .collect();
                let unsure = if live { t.client.may_run_on() } else { &[] };
                for left in unsure {
                    if let Some(at) = ends.iter().rposition(|end| *end == left.name) {
                        ends.remove(at);
                    }
                }
                (*t, ends, unsure)
            })
            .collect();
        let ended = ending.iter().any(|(_, ends, _)| !ends.is_empty());
        let unsure = ending.iter().any(|(_, _, unsure)| !unsure.is_empty());
        let listed = ended || unsure;
        if tabs.len() > 1 && !listed {
            ScrollArea::vertical()
                .max_height((size.y * 0.18).min(118.))
                .show(ui, |ui| {
                    for t in &tabs {
                        // A machine's are all on it, which the line above names.
                        let row = if self.closing.scope == Scope::Machine {
                            t.entry.name.clone()
                        } else {
                            format!("{}   ·   {}", t.entry.name, t.entry.destination())
                        };
                        ui.add(Label::new(row).truncate());
                    }
                });
        }
        // Only a window's close quits Desktop: a workspace's or a machine's closes it.
        let stop = if self.closing.scope == Scope::Window {
            "Stop and Quit"
        } else {
            "Stop and Close"
        };
        // Named in a sentence, the button's words stay on one line.
        let named = stop.replace(' ', "\u{a0}");
        // What closes: Desktop, this workspace, or this machine's.
        let closes = match self.closing.scope {
            Scope::Window => "Cellix closes",
            Scope::Workspace => "this workspace closes",
            Scope::Machine => "these workspaces close",
        };
        // Only those that answer are promised to end (#347).
        let does = |all: &str| match (ended, unsure) {
            (_, false) => format!("{named} ends {all}."),
            (true, true) => format!("{named} ends those that answer."),
            (false, true) => format!("{named} may not reach what runs."),
        };
        if keep {
            ui.label(if self.closing.scope == Scope::Window {
                format!("Keep Running leaves sessions and their jobs running. Desktop reopens them, attached, next launch. {}", does("them"))
            } else {
                format!("Keep Running leaves Cellix sessions available to reconnect. {}", does("running jobs"))
            });
        } else if jobs {
            ui.label(format!(
                "Some jobs cannot continue after {closes}. {}",
                does("running jobs")
            ));
        }
        if listed {
            Frame::new()
                // A tint of the words' own colour, which shows in light and dark alike.
                .fill(ui.visuals().text_color().gamma_multiply(0.07))
                .corner_radius(6)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 4.;
                    if ended {
                        ui.label(RichText::new(format!("{stop} ends")).strong());
                    }
                    for (t, ends, unsure) in ending.iter().filter(|_| ended) {
                        // Named below alone, where that's all it has.
                        if ends.is_empty() && !unsure.is_empty() {
                            continue;
                        }
                        if tabs.len() > 1 {
                            ui.add_space(4.);
                            let row = format!("{}   ·   {}", t.entry.name, t.entry.destination());
                            let row = if ends.is_empty() {
                                format!("{row}   ·   nothing running")
                            } else {
                                row
                            };
                            ui.add(Label::new(RichText::new(row).weak()).wrap());
                        }
                        ui.indent(("ends", &t.entry.name), |ui| {
                            for end in ends {
                                ui.add(Label::new(*end).wrap());
                            }
                        });
                    }
                    if unsure {
                        if ended {
                            ui.add_space(6.);
                        }
                        ui.label(RichText::new("May run on after that").strong());
                    }
                    for (t, _, unsure) in ending.iter().filter(|(_, _, u)| !u.is_empty()) {
                        if tabs.len() > 1 {
                            ui.add_space(4.);
                            let row = format!("{}   ·   {}", t.entry.name, t.entry.destination());
                            ui.add(Label::new(RichText::new(row).weak()).wrap());
                        }
                        ui.indent(("may-run-on", &t.entry.name), |ui| {
                            for left in *unsure {
                                let how = if left.starting {
                                    "still starting"
                                } else {
                                    "not answering"
                                };
                                let row = format!("{}   ·   {how}", left.name);
                                ui.add(Label::new(row).wrap());
                            }
                        });
                    }
                });
        }
        if !jobs && !keep && !states.is_empty() {
            ui.label("No jobs are running.");
        }
        if tabs.iter().any(|t| t.shell.is_some() || !t.client.live()) {
            ui.label("Attached terminals will close. Ordinary shell jobs may stop.");
        }
        if states.iter().any(|s| s.dirty) {
            ui.label("Cellix will ask about unsaved files before closing.");
        }
        ui.add_space(4.);
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let red = if ui.visuals().dark_mode {
                Color32::from_rgb(255, 154, 146)
            } else {
                Color32::from_rgb(166, 44, 47)
            };
            let label = if jobs || keep { stop } else { label };
            if ui
                .add(Button::new(RichText::new(label).color(ui.visuals().window_fill)).fill(red))
                .clicked()
            {
                DialogAction::Close
            } else if keep && ui.button("Keep Running").clicked() {
                DialogAction::Keep
            } else if ui.button("Cancel").clicked() {
                DialogAction::Back
            } else {
                DialogAction::None
            }
        })
        .inner
    }
}

fn session_controls(ui: &mut Ui, tab: &mut Tab, size: egui::Vec2, id: egui::Id) -> DialogAction {
    ui.set_width((size.x - 76.).clamp(200., 450.));
    ui.spacing_mut().interact_size.y = 32.;
    ui.spacing_mut().item_spacing = vec2(9., 10.);
    ui.heading("Connection details");
    let name = format!("{}   ·   {}", tab.entry.name, tab.entry.destination());
    ui.add(Label::new(RichText::new(&name).weak()).truncate())
        .on_hover_text(&name);
    ui.add_space(3.);
    {
        let shell = tab.in_shell && tab.shell_focus;
        let restartable = !shell && !standalone(&tab.entry);
        let terminal = tab.active();
        let state = terminal.connection_state();
        let healthy = matches!(state, State::Connected | State::Restored);
        let color = match (healthy, ui.visuals().dark_mode) {
            (true, true) => Color32::from_rgb(140, 196, 164),
            (true, false) => Color32::from_rgb(32, 112, 79),
            (false, true) => Color32::from_rgb(223, 183, 120),
            (false, false) => Color32::from_rgb(123, 77, 14),
        };
        Frame::NONE
            .fill(ui.visuals().panel_fill)
            .inner_margin(14)
            .corner_radius(9)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(10., 12.), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 4., color);
                    ui.add(
                        Label::new(RichText::new(terminal.label()).color(color).strong()).wrap(),
                    );
                });
                let message = match state {
                    State::Connected | State::Restored if shell => {
                        "The workspace terminal is ready for input."
                    }
                    State::Connected | State::Restored => "The session is ready for input.",
                    State::Connecting | State::Reattaching => {
                        "Waiting for the host to confirm the connection."
                    }
                    State::WaitingForNetwork | State::Retrying => {
                        "Input is paused while Cellix tries to reconnect."
                    }
                    State::Disconnected => "Reconnect to continue in this tab.",
                    State::Manual => "Complete sign-in in the terminal.",
                    State::Picking => "Choose a folder on the guest.",
                    State::Console => "Sign in, then choose Start Cellix at an empty shell prompt.",
                    State::Blocked(_) if terminal.ssh_server_stopped() =>
                        "This workspace’s server stopped while disconnected. Start again in the same folder to recover unsaved edits.",
                    State::Blocked(_) if terminal.can_reopen_folder() =>
                        "The original session is unavailable. Reopen this folder to join its current session or start a new one.",
                    State::Blocked(_) => "Check the connection before trying again.",
                };
                ui.weak(message);
            });
        let log = terminal.diagnostics();
        egui::CollapsingHeader::new("Technical details")
            .id_salt(id)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .max_height((size.y - 325.).clamp(54., 195.))
                    .show(ui, |ui| {
                        ui.add(
                            Label::new(RichText::new(&log).monospace().small())
                                .wrap()
                                .selectable(true),
                        );
                    });
            });
        ui.separator();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    Button::new(RichText::new("Done").color(ui.visuals().panel_fill))
                        .fill(ui.visuals().hyperlink_color),
                )
                .clicked()
            {
                return DialogAction::Back;
            }
            let reopen = terminal.can_reopen_folder();
            let retry = if reopen {
                terminal.reopen_label()
            } else {
                "Reconnect"
            };
            if !healthy
                && !terminal.writable()
                && !matches!(state, State::Connecting | State::Reattaching)
                && ui.button(retry).clicked()
            {
                return if reopen {
                    DialogAction::Reopen
                } else {
                    DialogAction::Retry
                };
            }
            if state != State::Disconnected && ui.button("Disconnect").clicked() {
                return DialogAction::Disconnect;
            }
            // Its server started again, as when it's hung and its palette can't answer.
            if restartable && ui.button("Restart Server").clicked() {
                return DialogAction::RestartServer;
            }
            DialogAction::None
        })
        .inner
    }
}

enum DialogAction {
    None,
    RestartServer,
    Close,
    Keep,
    Retry,
    Reopen,
    Disconnect,
    Back,
}

#[test]
#[cfg(unix)]
fn modal_keeps_workspace_visible_and_requires_confirmation() {
    use egui::{Event, Pos2, RawInput, Rect};
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            name: "Orchard".into(),
            space: app.space.clone(),
            kind: Kind::Shell,
            directory: dir.path().display().to_string(),
            ..Default::default()
        },
        None,
    );
    let frame = |app: &mut Desktop, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 720.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let click = |app: &mut Desktop, label: &str| {
        frame(app, vec![]);
        let labels = frame(app, vec![]);
        let pos = labels
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("{label} missing in {labels:?}"))
            .1;
        frame(app, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                app,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    frame(&mut app, vec![]);
    app.page = Page::Diagnostics;
    frame(&mut app, vec![]);
    let labels = frame(&mut app, vec![]);
    assert!(labels.iter().any(|(s, _)| s == "Quick search"));
    assert!(labels.iter().any(|(s, _)| s == "Connection details"));
    assert!(!labels.iter().any(|(s, _)| s.contains("disconnects=")));
    click(&mut app, "Technical details");
    assert!(
        frame(&mut app, vec![])
            .iter()
            .any(|(s, _)| s.contains("disconnects="))
    );
    frame(
        &mut app,
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.page == Page::Session);
    app.page = Page::Close;
    click(&mut app, "Cancel");
    assert!(app.page == Page::Session && app.tabs.len() == 1);
    app.page = Page::Close;
    click(&mut app, "Close workspace");
    assert!(app.tabs.is_empty() && app.page == Page::Home);
}
