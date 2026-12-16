//! A single draggable row for native window controls and workspace actions.
use egui::viewport::ResizeDirection as Edge;
use egui::{Context, CursorIcon, Rect, Sense, Ui, ViewportBuilder, ViewportCommand as Cmd, vec2};

pub fn viewport(mac: bool) -> ViewportBuilder {
    let v = ViewportBuilder::default();
    if mac {
        v.with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_titlebar_shown(false)
            .with_titlebar_buttons_shown(true)
    } else {
        v.with_decorations(false)
    }
}

fn maximized(ctx: &Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

pub fn background(ui: &mut Ui) {
    let mac = ui.ctx().os().is_mac();
    let mut bar = ui.max_rect();
    if mac {
        // AppKit places the native traffic lights in logical screen points.
        let inset = 82. / ui.ctx().zoom_factor();
        ui.add_space(inset);
        bar.min.x += inset;
    }
    let drag = ui.interact(
        bar,
        ui.scope_id().with("drag-window"),
        Sense::click_and_drag(),
    );
    if !ui.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        if drag.double_clicked() {
            ui.ctx()
                .send_viewport_cmd(Cmd::Maximized(!maximized(ui.ctx())));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(Cmd::StartDrag);
        }
    }
}

pub fn controls(ui: &mut Ui) {
    if ui.ctx().os().is_mac() {
        return;
    }
    let max = maximized(ui.ctx());
    for (name, cmd) in [
        ("Close window", Cmd::Close),
        (
            if max {
                "Restore window"
            } else {
                "Maximize window"
            },
            Cmd::Maximized(!max),
        ),
        ("Minimize window", Cmd::Minimized(true)),
    ] {
        let (r, resp) = ui.allocate_exact_size(vec2(36., 30.), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
        let close = matches!(cmd, Cmd::Close);
        let mut ink = ui.visuals().text_color();
        if resp.hovered() || resp.has_focus() {
            let fill = if close {
                ink = egui::Color32::WHITE;
                egui::Color32::from_rgb(204, 50, 62)
            } else {
                ink.gamma_multiply(0.10)
            };
            ui.painter().rect_filled(r, 5., fill);
        }
        let c = r.center();
        let pen = egui::Stroke::new(1.3, ink);
        let p = ui.painter();
        match &cmd {
            Cmd::Close => {
                for y in [-5., 5.] {
                    let d = vec2(5., y);
                    p.line_segment([c - d, c + d], pen);
                }
            }
            Cmd::Maximized(_) => {
                let b = Rect::from_center_size(c, vec2(10., 10.));
                if max {
                    p.line(
                        vec![
                            c + vec2(-2., -3.),
                            c + vec2(-2., -6.),
                            c + vec2(6., -6.),
                            c + vec2(6., 2.),
                            c + vec2(3., 2.),
                        ],
                        pen,
                    );
                }
                p.rect_stroke(
                    if max {
                        b.shrink(1.).translate(vec2(-1., 1.))
                    } else {
                        b
                    },
                    0.,
                    pen,
                    egui::StrokeKind::Middle,
                );
            }
            _ => {
                p.line_segment([c - vec2(5., 0.), c + vec2(5., 0.)], pen);
            }
        }
        if resp.on_hover_text(name).clicked() {
            ui.ctx().send_viewport_cmd(cmd);
        }
    }
    ui.separator();
}

/// What can be pressed shows the hand, as it does in VS Code and in Cellix itself: a widget
/// that takes presses and not drags (a button, a row, a tab, an icon), where nothing drawn
/// chose a pointer of its own. One that also takes drags chooses its own: a divider its
/// arrows, a text field its bar, a workspace the one its server asks for.
pub fn hand_over_presses(ctx: &Context) {
    if ctx.output(|o| o.cursor_icon) != CursorIcon::Default {
        return;
    }
    let hovered = ctx.interaction_snapshot(|s| s.hovered.clone());
    let press = hovered.into_iter().any(|id| {
        ctx.read_response(id)
            .is_some_and(|r| r.enabled() && r.sense.senses_click() && !r.sense.senses_drag())
    });
    if press {
        ctx.set_cursor_icon(CursorIcon::PointingHand);
    }
}

pub fn edges(ui: &mut Ui) {
    if ui.ctx().os().is_mac()
        || maximized(ui.ctx())
        || ui.input(|i| i.viewport().fullscreen.unwrap_or(false))
    {
        return;
    }
    let r = ui.ctx().content_rect();
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    if !r.contains(pos) {
        return;
    }
    let x = (pos.x - r.left()).min(r.right() - pos.x);
    let y = (pos.y - r.top()).min(r.bottom() - pos.y);
    if x.min(y) > 4. {
        return;
    }
    let edge = match (x <= 9., y <= 9., pos.x < r.center().x, pos.y < r.center().y) {
        (true, true, true, true) => (Edge::NorthWest, CursorIcon::ResizeNwSe),
        (true, true, false, true) => (Edge::NorthEast, CursorIcon::ResizeNeSw),
        (true, true, true, false) => (Edge::SouthWest, CursorIcon::ResizeNeSw),
        (true, true, false, false) => (Edge::SouthEast, CursorIcon::ResizeNwSe),
        (true, _, true, _) => (Edge::West, CursorIcon::ResizeHorizontal),
        (true, _, false, _) => (Edge::East, CursorIcon::ResizeHorizontal),
        (_, _, _, true) => (Edge::North, CursorIcon::ResizeVertical),
        _ => (Edge::South, CursorIcon::ResizeVertical),
    };
    if ui.input(|i| i.pointer.primary_pressed()) {
        ui.ctx().send_viewport_cmd(Cmd::BeginResize(edge.0));
    }
    ui.ctx().set_cursor_icon(edge.1);
}

#[test]
fn appkit_controls_remain_native_and_other_platforms_use_one_frame() {
    let v = viewport(true);
    assert_eq!(v.fullsize_content_view, Some(true));
    assert_eq!(v.titlebar_buttons_shown, Some(true));
    assert_eq!(v.title_shown, Some(false));
    assert_eq!(v.titlebar_shown, Some(false));
    assert_eq!(viewport(false).decorations, Some(false));
}

#[test]
fn titlebar_dispatches_window_commands_without_swallowing_app_actions() {
    use egui::{Event, Modifiers, PointerButton, RawInput, os::OperatingSystem, pos2};
    for os in [
        OperatingSystem::Mac,
        OperatingSystem::Windows,
        OperatingSystem::Nix,
    ] {
        let ctx = Context::default();
        ctx.set_os(os);
        let temp = tempfile::tempdir().unwrap();
        let mut app = crate::Desktop::load(temp.path().join("demo.json"), &ctx).unwrap();
        let mut frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(680., 440.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.draw(ui);
                edges(ui);
            });
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone()
        };
        frame(vec![]);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let start = pos2(170., 18.);
        let end = pos2(205., 18.);
        frame(vec![Event::PointerMoved(start), button(start, true)]);
        assert!(
            frame(vec![Event::PointerMoved(end)]).contains(&Cmd::StartDrag),
            "{os:?}"
        );
        frame(vec![button(end, false)]);
        if !os.is_mac() {
            let corner = pos2(679., 439.);
            assert!(
                frame(vec![Event::PointerMoved(corner), button(corner, true)])
                    .contains(&Cmd::BeginResize(Edge::SouthEast))
            );
            frame(vec![button(corner, false)]);
        }
        // Let the resize press expire before the next double-click.
        for _ in 0..22 {
            frame(vec![]);
        }
        let mut click = |x| {
            let pos = pos2(x, 18.);
            let mut commands = Vec::new();
            for pressed in [true, false] {
                commands.extend(frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ]));
            }
            commands
        };
        click(265.);
        let cmds = click(265.);
        assert!(cmds.contains(&Cmd::Maximized(true)), "{os:?} {cmds:?}");
        if !os.is_mac() {
            for (x, wanted) in [
                (656., Cmd::Close),
                (618., Cmd::Maximized(true)),
                (580., Cmd::Minimized(true)),
            ] {
                let got = click(x);
                assert!(got.contains(&wanted), "{os:?} {x} {got:?}");
            }
        }

        click(if os.is_mac() { 659. } else { 536. });
        assert!(app.page == crate::Page::Settings, "{os:?}");
    }
}
