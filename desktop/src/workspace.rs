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

impl Desktop {
    pub(super) fn toggle_split(&mut self) {
        self.tabs[self.current].active().focus_on_entry(true);
        if self.split.take().is_some() {
            return;
        }
        if self.tabs.len() < 2 {
            self.page = Page::Home;
            self.split = Some([self.current, self.current]);
        } else {
            self.split = Some([self.current, (self.current + 1) % self.tabs.len()]);
        }
    }

    fn pane(&mut self, ui: &mut Ui, i: usize, size: f32) {
        let tab = &mut self.tabs[i];
        let active = self.current == i && ui.is_enabled();
        let terminal = &mut tab.client;
        let state = terminal.connection_state();
        if !matches!(
            state,
            State::Connected | State::Restored | State::Manual | State::Picking
        ) {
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
                            if state == State::Blocked(recovery::Failure::ConsoleBusy) {
                                ui.colored_label(
                                    color,
                                    "Vitrine console in use. Leave the other console, then retry.",
                                );
                            } else {
                                ui.colored_label(color, terminal.label());
                            }
                            if matches!(state, State::Connecting | State::Reattaching) {
                                ui.spinner();
                            } else {
                                let reopen = terminal.can_reopen_folder();
                                let label = if reopen { "Reopen folder" } else { "Retry" };
                                if ui.button(label).clicked() {
                                    if reopen {
                                        self.running.forget_runtime(terminal.identity());
                                        terminal.reopen_folder();
                                    } else {
                                        terminal.retry();
                                    }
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
                for (r, terminal, is_shell) in [
                    (editor, &mut tab.client, false),
                    (shell, tab.shell.as_mut().unwrap(), true),
                ] {
                    let mut child = ui.new_child(UiBuilder::new().id_salt(is_shell).max_rect(r));
                    child.set_clip_rect(r);
                    terminal.focus_on_entry(active && tab.shell_focus == is_shell);
                    terminal.show(&mut child, size);
                }
                return;
            }
        }
        let terminal = tab.active();
        terminal.focus_on_entry(active);
        terminal.show(ui, size);
    }

    pub(super) fn workspace(&mut self, ui: &mut Ui, size: f32) {
        let Some([a, b]) = self
            .split
            .filter(|pair| pair[0] != pair[1] && pair.contains(&self.current) && !self.focus)
        else {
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
        tab.client.show(ui, self.library.font.unwrap_or(15.));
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
