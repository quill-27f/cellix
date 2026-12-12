use super::*;
use egui::{Frame, RichText, Sense, Stroke, UiBuilder, vec2};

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
        let state = terminal.label();
        if !terminal.live() && state != "Connected" {
            let warning = if ui.visuals().dark_mode {
                Color32::from_rgb(223, 183, 120)
            } else {
                Color32::from_rgb(123, 77, 14)
            };
            Frame::NONE
                .fill(warning.gamma_multiply(0.10))
                .inner_margin(10.)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(warning, &state);
                        if !terminal.writable() {
                            ui.weak("Input paused");
                            if ui.button("Retry").clicked() {
                                terminal.retry();
                            }
                        }
                        if ui.button("Details").clicked() {
                            self.current = i;
                            self.page = Page::Diagnostics;
                        }
                    });
                });
        }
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
                self.tabs[i].entry.destination()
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

    pub(super) fn compass(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let accent = if dark {
            Color32::from_rgb(185, 162, 241)
        } else {
            Color32::from_rgb(104, 68, 175)
        };
        let line = if dark {
            Color32::from_rgb(52, 55, 65)
        } else {
            Color32::from_rgb(205, 208, 220)
        };
        let card = Frame::NONE
            .fill(ui.visuals().window_fill)
            .stroke(Stroke::new(1., line))
            .corner_radius(10)
            .inner_margin(16.);
        ui.add_space(12.);
        ui.label(
            RichText::new("ACROSS ENVIRONMENTS")
                .color(accent)
                .small()
                .strong(),
        );
        ui.label(RichText::new("Global Compass").size(28.).strong());
        ui.weak("Project status across your open workspaces");
        ui.add_space(12.);
        let connected = self.tabs.iter().filter(|t| t.client.live()).count();
        let needs = self
            .tabs
            .iter()
            .filter(|t| t.client.live())
            .flat_map(|t| t.client.alerts())
            .filter(|a| a.needs)
            .count();
        ui.columns(3, |cols| {
            for (ui, (label, n)) in cols.iter_mut().zip([
                ("Workspaces", self.tabs.len()),
                ("Connected", connected),
                ("Needs you", needs),
            ]) {
                card.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.weak(label);
                    ui.label(RichText::new(n.to_string()).size(25.).strong());
                });
            }
        });
        ui.add_space(14.);
        let mut open = None;
        for (i, t) in self.tabs.iter().enumerate() {
            let r = card
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&t.entry.name).strong().size(16.));
                        ui.weak(format!(
                            "{}    ·    {}",
                            t.entry.destination(),
                            t.client.label()
                        ));
                    });
                    let alerts = t.client.alerts();
                    if let Some(item) = alerts.iter().find(|a| a.needs).or_else(|| alerts.first()) {
                        if !t.client.live() {
                            ui.weak("Last received update");
                        }
                        ui.label(&item.title);
                    } else {
                        ui.weak(&t.entry.directory);
                    }
                })
                .response
                .interact(Sense::click());
            if r.hovered() {
                ui.painter().rect_stroke(
                    r.rect,
                    10.,
                    Stroke::new(1., accent),
                    egui::StrokeKind::Inside,
                );
            }
            if r.clicked() {
                open = Some(i);
            }
        }
        if let Some(i) = open {
            self.select(i);
        }
        if self.tabs.is_empty() {
            ui.label("Open a workspace to see its status here.");
        }
        ui.add_space(8.);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add workspace").clicked() {
                self.add_current();
            }
            if ui.button("Notifications").clicked() {
                self.page = Page::Notifications;
            }
        });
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
