use super::*;
use egui::{Frame, Sense, Stroke, UiBuilder, vec2};
use recovery::State;

// horizontal_wrapped starts with the interaction height. Give labels the
// same center line as the padded buttons before the first widget is placed.
fn action_row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 30.;
        ui.horizontal_wrapped(contents);
    });
}

// Only the close affordance hides the dock. Its background focuses the shell.
fn dock_header(ui: &mut Ui, bar: egui::Rect, entry: &Bookmark, active: bool) -> bool {
    use egui::{Align2, FontId, Rect};
    let painter = ui.painter_at(bar);
    let muted = ui.visuals().weak_text_color();
    let ink = if active {
        ui.visuals().hyperlink_color
    } else {
        muted
    };
    painter.rect_filled(bar, 0., ui.visuals().window_fill);
    painter.hline(
        bar.x_range(),
        bar.top(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let icon = bar.left_center() + vec2(12., 0.);
    painter.line(
        vec![
            icon + vec2(0., -5.),
            icon + vec2(5., 0.),
            icon + vec2(0., 5.),
        ],
        Stroke::new(1.6, ink),
    );
    painter.line_segment(
        [icon + vec2(6., 5.), icon + vec2(13., 5.)],
        Stroke::new(1.6, ink),
    );
    let close = Rect::from_center_size(bar.right_center() - vec2(18., 0.), vec2(26., 26.));
    let button = ui
        .interact(close, ui.scope_id().with("hide-dock"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Hide terminal · Ctrl + `");
    button.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), "Hide terminal")
    });
    if button.hovered() {
        painter.rect_filled(close, 5., ui.visuals().widgets.hovered.bg_fill);
    }
    for direction in [-1., 1.] {
        let d = vec2(4.5, 4.5 * direction);
        painter.line_segment(
            [close.center() - d, close.center() + d],
            Stroke::new(
                1.5,
                if button.hovered() {
                    ui.visuals().text_color()
                } else {
                    muted
                },
            ),
        );
    }
    let mut label = bar;
    label.max.x = close.left() - 8.;
    if bar.width() > 320. {
        let hint = painter.text(
            label.right_center(),
            Align2::RIGHT_CENTER,
            "Ctrl + `",
            FontId::proportional(11.5),
            muted,
        );
        label.max.x = hint.left() - 12.;
    }
    let p = painter.with_clip_rect(label);
    let title = p.text(
        icon + vec2(22., 0.),
        Align2::LEFT_CENTER,
        "Terminal",
        FontId::proportional(13.),
        ui.visuals().text_color(),
    );
    if active {
        p.hline(
            bar.left() + 10. ..=title.right() + 8.,
            bar.bottom() - 1.,
            Stroke::new(2., ink),
        );
    }
    p.text(
        title.right_center() + vec2(13., 0.),
        Align2::LEFT_CENTER,
        entry.destination(),
        FontId::proportional(12.),
        muted,
    );
    button.clicked()
}

pub(crate) enum Press {
    Retry,
    Details,
    /// Ends a connection that has gone long without an answer.
    Cancel,
}

/// The one action a row of buttons leads with, filled in the accent.
fn primary(ui: &Ui, label: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(label).color(ui.visuals().panel_fill))
        .fill(ui.visuals().hyperlink_color)
}

/// Where a workspace will be while its connection is made or remade: a
/// spinner, the words its row has, where it's going, and Details, with
/// Try now while an automatic attempt waits its turn. When it couldn't be
/// made and nothing came back to show, the same place says so and why,
/// with Retry.
pub(crate) fn connecting(
    ui: &mut Ui,
    terminal: &Terminal,
    entry: &Bookmark,
    host: &str,
) -> Option<Press> {
    use egui::{Align, Button, Layout, RichText};
    let state = terminal.connection_state();
    let rect = ui.available_rect_before_wrap();
    ui.painter().rect_filled(rect, 0., ui.visuals().panel_fill);
    ui.allocate_rect(rect, Sense::hover());
    let name = &entry.name;
    let failed = state.couldnt_connect();
    let detail = match (state, terminal.retry_in()) {
        _ if failed.is_some() => format!("{}.", failed.unwrap_or_default()),
        (_, Some(seconds)) => {
            format!("The connection to {host} dropped. Trying again in {seconds}s.")
        }
        (State::WaitingForNetwork, _) => {
            format!("{host} is out of reach. Cellix reconnects when the network is back.")
        }
        _ if terminal.server_starting() => "Starting the workspace server…".into(),
        (State::Reattaching, _) => format!("{name} kept running on {host}. Joining it again."),
        // A guest's folder picker has no folder yet.
        _ if entry.directory.is_empty() => format!("Reaching {host}."),
        _ => format!("Opening {name} on {host}."),
    };
    let again = failed.is_some() || matches!(state, State::Retrying | State::WaitingForNetwork);
    let width = (rect.width() - 48.).clamp(60., 460.);
    // Past 20 s with no answer: whom it waits for, and a way to stop waiting.
    let long = terminal.long_wait();
    let block = egui::Rect::from_center_size(
        rect.center(),
        vec2(width, if long.is_some() { 190. } else { 150. }),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(block)
            .layout(Layout::top_down(Align::Center)),
    );
    let (mark, _) = child.allocate_exact_size(vec2(24., 24.), Sense::hover());
    if failed.is_some() {
        // A warning in amber, darker on a light ground to stay readable.
        let warn = if child.visuals().dark_mode {
            Color32::from_rgb(223, 183, 120)
        } else {
            Color32::from_rgb(168, 107, 0)
        };
        let p = child.painter();
        p.circle_stroke(mark.center(), 10., egui::Stroke::new(2., warn));
        p.line_segment(
            [mark.center() - vec2(0., 5.), mark.center() + vec2(0., 1.5)],
            egui::Stroke::new(2., warn),
        );
        p.circle_filled(mark.center() + vec2(0., 5.), 1.3, warn);
    } else {
        let ink = child.visuals().text_color();
        crate::chrome::spinner(&child, mark.center(), 10., ink);
    }
    child.add_space(14.);
    let title = match failed {
        Some(_) => "Couldn't connect",
        None => state.progress().unwrap_or_default(),
    };
    child.label(RichText::new(title).size(17.).strong());
    child.add_space(6.);
    child.add(egui::Label::new(RichText::new(detail).size(13.).weak()).wrap());
    if let Some(words) = &long {
        child.add_space(6.);
        child.add(egui::Label::new(RichText::new(words.as_str()).size(13.).weak()).wrap());
    }
    child.add_space(16.);
    let buttons = if again || long.is_some() { 2. } else { 1. };
    let size = vec2(96., 30.);
    let row = vec2(buttons * size.x + (buttons - 1.) * 18., size.y);
    let mut pressed = None;
    child.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 18.;
        let retry = if failed.is_some() { "Retry" } else { "Try now" };
        if again && ui.add(primary(ui, retry).min_size(size)).clicked() {
            pressed = Some(Press::Retry);
        }
        if long.is_some() && ui.add(Button::new("Cancel").min_size(size)).clicked() {
            pressed = Some(Press::Cancel);
        }
        if ui.add(Button::new("Details").min_size(size)).clicked() {
            pressed = Some(Press::Details);
        }
    });
    pressed
}

impl Desktop {
    fn pane(&mut self, ui: &mut Ui, i: usize, size: f32) {
        let host = self.library.machine_label(&self.tabs[i].entry).to_owned();
        let tab = &mut self.tabs[i];
        let active = self.current == i && ui.is_enabled();
        let terminal = &mut tab.client;
        let state = terminal.connection_state();
        // While a remote connection is made or remade with nothing back yet,
        // the pane says so where the workspace will be, not over the last
        // connection's picture.
        let waiting = terminal.waiting() || terminal.failed_blank();
        if !waiting
            && !matches!(
                state,
                State::Connected | State::Restored | State::Manual | State::Picking
            )
        {
            let console = state == State::Console;
            let color = if console {
                ui.visuals().text_color()
            } else if ui.visuals().dark_mode {
                Color32::from_rgb(223, 183, 120)
            } else {
                Color32::from_rgb(123, 77, 14)
            };
            Frame::NONE
                .fill(ui.visuals().panel_fill)
                .inner_margin(10.)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    action_row(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 18.;
                        if console && terminal.login_action(ui) {
                            return;
                        }
                        if console {
                            ui.label("Sign in if needed. Start at an empty shell prompt.");
                            if ui
                                .button(if terminal.picker() {
                                    "Choose folder"
                                } else {
                                    "Start Cellix"
                                })
                                .clicked()
                            {
                                terminal.start_console();
                            }
                        } else {
                            if terminal.ssh_server_stopped() {
                                ui.colored_label(
                                    color,
                                    "This workspace’s server stopped while disconnected.",
                                );
                            } else if state == State::Blocked(recovery::Failure::ConsoleBusy) {
                                ui.colored_label(
                                    color,
                                    "Vitrine console in use. Leave the other console, then retry.",
                                );
                            } else if let Some(why) = state.couldnt_connect() {
                                ui.colored_label(color, format!("Couldn't connect · {why}"));
                            } else {
                                ui.colored_label(
                                    color,
                                    state
                                        .progress()
                                        .map_or_else(|| terminal.label(), str::to_owned),
                                );
                            }
                            if matches!(state, State::Connecting | State::Reattaching) {
                                let (mark, _) =
                                    ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
                                let ink = ui.visuals().weak_text_color();
                                crate::chrome::spinner(ui, mark.center(), 6., ink);
                                if let Some(words) = terminal.long_wait() {
                                    ui.label(words);
                                    if ui.button("Cancel").clicked() {
                                        terminal.disconnect();
                                    }
                                }
                            } else {
                                let reopen = terminal.can_reopen_folder();
                                let label = if reopen {
                                    terminal.reopen_label()
                                } else {
                                    "Retry"
                                };
                                if ui.add(primary(ui, label)).clicked() {
                                    if reopen {
                                        self.running.forget_runtime(terminal.identity());
                                        terminal.reopen_folder();
                                    } else {
                                        terminal.retry();
                                    }
                                    tab.disconnected = false;
                                    tab.shell_focus = false;
                                }
                                if terminal.offer_identity_retry() && ui.button("Retry").clicked() {
                                    terminal.retry();
                                    tab.disconnected = false;
                                    tab.shell_focus = false;
                                }
                            }
                        }
                        if ui.button("Details").clicked() {
                            tab.shell_focus = false;
                            self.current = i;
                            self.page = Page::Diagnostics;
                        }
                    });
                });
        }
        if tab.in_shell && tab.shell.is_some() && ui.available_height() > 200. {
            let outer = ui.available_rect_before_wrap();
            let top = outer.bottom() - (outer.height() * 0.32).max(108.);
            let mut editor = outer;
            editor.max.y = top;
            let mut shell = outer;
            shell.min.y = top + 32.;
            let mut bar = outer;
            bar.min.y = top;
            bar.max.y = shell.top();
            if active
                && let Some(pos) = ui.input(|k| {
                    k.pointer
                        .any_pressed()
                        .then(|| k.pointer.interact_pos())
                        .flatten()
                })
                && outer.contains(pos)
            {
                tab.shell_focus = pos.y >= top;
            }
            if dock_header(ui, bar, &tab.entry, active && tab.shell_focus) {
                tab.toggle_shell();
            } else {
                let mut pressed = None;
                for (r, terminal, is_shell) in [
                    (editor, &mut tab.client, false),
                    (shell, tab.shell.as_mut().unwrap(), true),
                ] {
                    let mut child = ui.new_child(UiBuilder::new().id_salt(is_shell).max_rect(r));
                    child.set_clip_rect(r);
                    terminal.focus_on_entry(active && tab.shell_focus == is_shell);
                    if waiting && !is_shell {
                        pressed = connecting(&mut child, terminal, &tab.entry, &host);
                    } else {
                        terminal.show(&mut child, size);
                    }
                }
                self.pressed(i, pressed);
                return;
            }
        }
        let shell = tab.in_shell && tab.shell_focus && tab.shell.is_some();
        let entry = tab.entry.clone();
        let terminal = tab.active();
        terminal.focus_on_entry(active);
        if waiting && !shell {
            let pressed = connecting(ui, terminal, &entry, &host);
            self.pressed(i, pressed);
        } else {
            terminal.show(ui, size);
        }
    }

    fn pressed(&mut self, i: usize, pressed: Option<Press>) {
        let tab = &mut self.tabs[i];
        match pressed {
            Some(Press::Retry) => {
                tab.client.retry();
                tab.disconnected = false;
                tab.shell_focus = false;
            }
            Some(Press::Details) => {
                tab.shell_focus = false;
                self.current = i;
                self.page = Page::Diagnostics;
            }
            Some(Press::Cancel) => {
                tab.active().disconnect();
                tab.shell_focus = false;
            }
            None => {}
        }
    }

    pub(super) fn workspace(&mut self, ui: &mut Ui, size: f32) {
        let Some([a, b]) = self.visible_split() else {
            self.pane(ui, self.current, size);
            return;
        };
        let rect = ui.available_rect_before_wrap();
        let wide = rect.width() >= 800.;
        let axis = if wide { 0 } else { 1 };
        let pos = rect.min[axis] + self.divider * rect.size()[axis];
        let mut line = rect;
        line.min[axis] = pos - 3.;
        line.max[axis] = pos + 3.;
        let drag = ui
            .interact(line, ui.scope_id().with("resize"), Sense::drag())
            .on_hover_cursor(if wide {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        if drag.dragged()
            && let Some(p) = drag.interact_pointer_pos()
        {
            self.divider =
                ((p[axis] - rect.min[axis]) / rect.size()[axis].max(1.)).clamp(0.25, 0.75);
        }
        if drag.double_clicked() {
            self.divider = 0.5
        }
        let accent = if ui.visuals().dark_mode {
            Color32::from_rgb(185, 162, 241)
        } else {
            Color32::from_rgb(104, 68, 175)
        };
        ui.painter().rect_filled(
            line,
            0.,
            if drag.hovered() || drag.dragged() {
                accent
            } else {
                ui.visuals().window_fill
            },
        );
        let mut left = rect;
        left.max[axis] = pos - 3.;
        let mut right = rect;
        right.min[axis] = pos + 3.;
        for (i, pane) in [(a, left), (b, right)] {
            if ui.is_enabled()
                && ui.input(|k| {
                    k.pointer.any_pressed()
                        && k.pointer.interact_pos().is_some_and(|p| pane.contains(p))
                })
            {
                self.current = i;
                self.space = self.tabs[i].entry.space.clone();
            }
        }
        for (i, pane) in [(a, left), (b, right)] {
            let mut view = ui.new_child(UiBuilder::new().id_salt(i).max_rect(pane));
            view.set_clip_rect(pane);
            let name = format!(
                "{}   ·   {}",
                self.tabs[i].entry.name,
                self.library.machine_label(&self.tabs[i].entry)
            );
            let active = i == self.current;
            let (r, _) = view.allocate_exact_size(vec2(pane.width(), 28.), Sense::hover());
            view.painter()
                .rect_filled(r, 0., view.visuals().window_fill);
            view.painter().text(
                r.left_center() + vec2(12., 0.),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(13.),
                if active {
                    accent
                } else {
                    view.visuals().weak_text_color()
                },
            );
            if active {
                view.painter()
                    .line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(2., accent));
            }
            self.pane(&mut view, i, size);
        }
    }

    pub(super) fn leave_compass(&mut self) {
        if let Some((entry, _)) = self.compass_target.take()
            && let Some(tab) = self.tabs.iter_mut().find(|t| t.entry.same_target(&entry))
        {
            tab.client.set_compass(false);
        }
    }

    // One connected editor per machine supplies that machine's own tracking
    // file, timeline, Manage actions and project briefs. Never infer tracking
    // from a saved bookmark, shell or the list of open tabs.
    pub(super) fn compass(&mut self, ui: &mut Ui) {
        // A live editor supplies the report, but a reconnect or a slow first
        // state message must not change which machines the user can choose.
        let mut machines = std::collections::BTreeMap::new();
        let local = Bookmark {
            space: self.space.clone(),
            ..Default::default()
        };
        machines.insert(local.machine_key(), (&local, None));
        let saved: Vec<_> = self
            .library
            .machines
            .iter()
            .map(|m| m.entry(&self.space))
            .collect();
        for b in saved
            .iter()
            .chain(&self.library.bookmarks)
            .chain(self.tabs.iter().map(|t| &t.entry))
        {
            if b.kind != Kind::Custom {
                machines.entry(b.machine_key()).or_insert((b, None));
            }
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            if !standalone(&tab.entry) && tab.client.compass_state().is_some() {
                let key = tab.entry.machine_key();
                if let Some((_, editor)) = machines.get_mut(&key)
                    && (i == self.current || editor.is_none())
                {
                    *editor = Some(i);
                }
            }
        }
        let active = self.compass_target.as_ref().and_then(|(entry, _)| {
            machines
                .get(&entry.machine_key())?
                .1
                .filter(|&i| self.tabs[i].entry.same_target(entry))
        });
        let mut selected = active
            .or_else(|| {
                machines
                    .get(&self.tabs.get(self.current)?.entry.machine_key())?
                    .1
            })
            .or_else(|| machines.values().find_map(|(_, editor)| *editor));
        let mut browse = None;
        Frame::NONE.inner_margin(10).show(ui, |ui| {
            action_row(ui, |ui| {
                ui.weak("Machine");
                for &(entry, editor) in machines.values() {
                    let name = self.library.machine_label(entry);
                    let response =
                        ui.selectable_label(editor.is_some() && editor == selected, name);
                    if editor.is_none() {
                        if response
                            .on_hover_text("Open a workspace to view tracked projects")
                            .clicked()
                        {
                            browse = Some(entry.clone());
                        }
                    } else if response.clicked() {
                        selected = editor;
                    }
                }
            });
        });
        if let Some(entry) = browse {
            self.leave_compass();
            self.browse_machine(entry, ui.ctx());
            return;
        }
        let Some(index) = selected else {
            self.leave_compass();
            ui.add_space(60.);
            ui.vertical_centered(|ui| {
                ui.heading("Global Compass");
                ui.weak(
                    "Connect a workspace with Cellix 0.34.5 or later to view tracked projects.",
                );
            });
            return;
        };
        if active != Some(index) {
            self.leave_compass();
            let tab = &mut self.tabs[index];
            tab.client.set_compass(true);
            self.compass_target = Some((tab.entry.clone(), Some(std::time::Instant::now())));
        }
        let tab = &mut self.tabs[index];
        if tab.client.compass_state() != Some(true) {
            if let Some((_, Some(start))) = self.compass_target.as_ref() {
                if start.elapsed() < std::time::Duration::from_secs(5) {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(75));
                    ui.spinner();
                } else {
                    ui.label(
                        "Compass is unavailable. Finish any open dialog in Cellix and try again.",
                    );
                }
            } else {
                // A project or Back was selected in the embedded layer.
                tab.in_shell = false;
                tab.shell_focus = false;
                self.select(index);
            }
            return;
        }
        if let Some((_, pending)) = &mut self.compass_target {
            pending.take();
        }
        tab.client.focus_on_entry(true);
        tab.client.show(ui, self.library.appearance.terminal_size());
    }
}

#[test]
#[cfg(unix)]
fn typing_in_a_split_only_reaches_the_selected_shell() {
    let root = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(root.path().join("settings.json"), &ctx).unwrap();
    for name in ["first", "second"] {
        let path = root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        let entry = Bookmark {
            name: name.into(),
            space: "Personal".into(),
            kind: Kind::Shell,
            directory: path.display().to_string(),
            ..Default::default()
        };
        let client = Terminal::new(
            Profile::Shell {
                executable: "/bin/sh".into(),
                directory: path,
            },
            None,
        );
        app.tabs.push(Tab {
            entry,
            client,
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(0);
    app.toggle_split();
    for tick in 0..100 {
        if tick == 10 {
            app.select(1);
        }
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(1280., 720.),
            )),
            ..Default::default()
        };
        if [5, 15].contains(&tick) {
            input
                .events
                .push(egui::Event::Text(format!("echo {tick} >> input")));
            input.events.push(egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        for tab in &mut app.tabs {
            tab.client.tick(&ctx);
        }
        let mut output = ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        if tick > 25 && root.path().join("second/input").is_file() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    for (file, value) in [("first/input", "5"), ("second/input", "15")] {
        assert_eq!(
            std::fs::read_to_string(root.path().join(file))
                .unwrap()
                .trim(),
            value
        );
    }
    app.toggle_split();
    assert!(app.split.is_none());
}

#[test]
#[cfg(unix)]
fn dock_focus_survives_widget_changes_and_only_the_close_icon_hides_it() {
    use egui::{Event, PointerButton, RawInput, Rect, pos2};
    let root = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(root.path().join("settings.json"), &ctx).unwrap();
    let shell = |name: &str| {
        let directory = root.path().join(name);
        std::fs::create_dir(&directory).unwrap();
        Terminal::new(
            Profile::Shell {
                executable: "/bin/sh".into(),
                directory,
            },
            None,
        )
    };
    app.tabs.push(Tab {
        entry: Bookmark {
            name: "Editor".into(),
            space: "Work".into(),
            directory: root.path().display().to_string(),
            ..Default::default()
        },
        client: shell("editor"),
        shell: Some(shell("dock")),
        in_shell: true,
        shell_focus: true,
        disconnected: false,
    });
    let frame = |app: &mut Desktop, events| {
        app.tabs[0].client.tick(&ctx);
        app.tabs[0].shell.as_mut().unwrap().tick(&ctx);
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280., 720.))),
                events,
                ..Default::default()
            },
            |ui| app.workspace(ui, 15.),
        );
        out.textures_delta.clear();
    };
    let click = |app: &mut Desktop, pos| {
        for pressed in [true, false] {
            frame(
                app,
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
    };
    let paste = |app: &mut Desktop, value: &str| {
        ctx.memory_mut(|m| m.request_focus(egui::Id::unique("previous-dialog")));
        frame(
            app,
            vec![
                Event::Paste(format!("echo {value} >> input")),
                Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
    };
    frame(&mut app, vec![]);
    click(&mut app, pos2(115., 140.));
    paste(&mut app, "first");
    click(&mut app, pos2(85., 506.));
    assert!(app.tabs[0].in_shell && app.tabs[0].shell_focus);
    paste(&mut app, "second");
    click(&mut app, pos2(1262., 506.));
    assert!(!app.tabs[0].in_shell);
    paste(&mut app, "third");
    for _ in 0..150 {
        if std::fs::read_to_string(root.path().join("editor/input"))
            .is_ok_and(|s| s.contains("third"))
            && root.path().join("dock/input").is_file()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("editor/input")).unwrap(),
        "first\nthird\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("dock/input")).unwrap(),
        "second\n"
    );
}

#[test]
fn machine_and_recovery_rows_center_text_and_controls() {
    let ctx = Context::default();
    style::install(&ctx);
    let mut output = ctx.run_ui(Default::default(), |ui| {
        action_row(ui, |ui| {
            ui.weak("Machine");
            let _ = ui.selectable_label(true, "Local");
            let _ = ui.selectable_label(false, "Workstation");
        });
        action_row(ui, |ui| {
            ui.label("Session ended");
            let _ = ui.button("Retry");
            let _ = ui.button("Details");
        });
    });
    output.textures_delta.clear();
    let y = |word| {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == word => {
                    Some(t.pos.y + t.galley.size().y / 2.)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {word}"))
    };
    for (a, b) in [
        ("Machine", "Local"),
        ("Machine", "Workstation"),
        ("Session ended", "Retry"),
        ("Retry", "Details"),
    ] {
        assert!((y(a) - y(b)).abs() <= 1., "{a} {} vs {b} {}", y(a), y(b));
    }
}
