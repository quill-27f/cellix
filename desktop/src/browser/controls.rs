//! Browser controls use the same Inter type, icons and keyboard focus as
//! Desktop. The rectangle left between the controls belongs to WebKit.
use super::{Browser, State, mac};
use crate::chrome::{Icon, draw};
use cellix_wire::WireCommand;
use egui::{Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub(super) const ROW: f32 = 30.;

pub(super) fn colour(ui: &Ui, dark: u32, light: u32) -> Color32 {
    let [_, r, g, b] = if ui.visuals().dark_mode { dark } else { light }.to_be_bytes();
    Color32::from_rgb(r, g, b)
}
pub(super) fn text(ui: &Ui) -> Color32 {
    colour(ui, 0xeeeeef, 0x2a2d42)
}
pub(super) fn dim(ui: &Ui) -> Color32 {
    colour(ui, 0x98999b, 0x585c76)
}
pub(super) fn accent(ui: &Ui) -> Color32 {
    colour(ui, 0x76a8ff, 0x1a5ae0)
}
pub(super) fn gold(ui: &Ui) -> Color32 {
    colour(ui, 0xd8be87, 0x8a5a00)
}
pub(super) fn line(ui: &Ui) -> Color32 {
    colour(ui, 0x2d2f32, 0xdfe2ec)
}
pub(super) fn strip(row: Rect, left: f32, width: f32) -> Rect {
    Rect::from_min_size(row.min + vec2(left, 0.), vec2(width.max(0.), row.height()))
}
pub(super) fn row(pane: Rect, top: f32) -> Rect {
    Rect::from_min_size(pos2(pane.left(), top), vec2(pane.width(), ROW))
}
pub(super) fn rule(ui: &Ui, row: Rect, ink: Color32) {
    ui.painter()
        .hline(row.x_range(), row.bottom() - 0.5, Stroke::new(1., ink));
}

pub(super) fn label(ui: &Ui, area: Rect, s: &str, ink: Color32) -> f32 {
    if !area.is_positive() {
        return 0.;
    }
    let mut job =
        egui::text::LayoutJob::simple_singleline(s.into(), FontId::proportional(13.), ink);
    job.wrap.max_width = area.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let size = galley.size();
    ui.painter().with_clip_rect(area).galley(
        area.left_center() - vec2(0., size.y / 2.),
        galley,
        ink,
    );
    size.x
}

pub(super) fn press(ui: &Ui, area: Rect, name: &str, selected: bool) -> bool {
    let response = ui
        .interact(area, ui.scope_id().with(name), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(name);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    if response.hovered() || response.has_focus() || selected {
        ui.painter().rect_filled(
            area.shrink2(vec2(3., 4.)),
            5.,
            colour(ui, 0x2c2e31, 0xe1e5ef),
        );
    }
    response.clicked()
}

pub(super) fn star(ui: &Ui, center: Pos2, ink: Color32) {
    for (x, y) in [(0., 6.), (6., 0.), (4.2, 4.2), (4.2, -4.2)] {
        let v = vec2(x, y);
        ui.painter()
            .line_segment([center - v, center + v], Stroke::new(1.25, ink));
    }
}

enum Glyph {
    Back,
    Forward,
    Reload,
    Cancel,
    Camera,
    Comment,
    Tools,
    Lock,
}
fn glyph(ui: &Ui, center: Pos2, kind: Glyph, ink: Color32) {
    let p = ui.painter();
    let at = |x, y| center + vec2(x, y);
    let pen = Stroke::new(1.4, ink);
    let shape = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            pen,
        ));
    };
    match kind {
        Glyph::Back => shape(&[(2., -4.), (-2., 0.), (2., 4.)]),
        Glyph::Forward => draw(ui, center, Icon::Next, ink),
        Glyph::Cancel => draw(ui, center, Icon::Close, ink),
        Glyph::Reload => {
            let arc = (0..=26)
                .map(|i| {
                    let a = (i as f32) * 0.20;
                    at(a.cos() * 6., a.sin() * 6.)
                })
                .collect();
            p.add(egui::Shape::line(arc, pen));
            shape(&[(0., -3.), (5., -3.), (5., -8.)]);
        }
        Glyph::Lock => {
            p.rect_stroke(
                Rect::from_center_size(at(0., 2.), vec2(10., 7.)),
                1.6,
                pen,
                StrokeKind::Middle,
            );
            shape(&[
                (-3., -2.),
                (-3., -5.),
                (-1.5, -6.5),
                (1.5, -6.5),
                (3., -5.),
                (3., -2.),
            ]);
        }
        Glyph::Camera => {
            shape(&[
                (-7., -4.),
                (-3., -4.),
                (-2., -6.),
                (2., -6.),
                (3., -4.),
                (7., -4.),
                (7., 6.),
                (-7., 6.),
                (-7., -4.),
            ]);
            p.circle_stroke(at(0., 1.), 3., pen);
        }
        Glyph::Comment => shape(&[
            (-7., -6.),
            (7., -6.),
            (7., 4.),
            (0., 4.),
            (-4., 7.),
            (-4., 4.),
            (-7., 4.),
            (-7., -6.),
        ]),
        Glyph::Tools => {
            shape(&[(-3., -4.), (-7., 0.), (-3., 4.)]);
            shape(&[(3., -4.), (7., 0.), (3., 4.)]);
        }
    }
}

impl Browser {
    pub(super) fn tabs(&mut self, ui: &Ui, bar: Rect, state: &State) {
        let title = if !state.title.is_empty() {
            state.title.as_str()
        } else if !self.url.is_empty() && self.url != "about:blank" {
            &self.url
        } else {
            "Browser"
        };
        draw(ui, bar.left_center() + vec2(17., 0.), Icon::Search, dim(ui));
        let w = label(ui, strip(bar, 33., bar.width() - 75.), title, text(ui));
        let close = strip(bar, w + 39., 28.);
        if press(ui, close, "Close browser", false) {
            self.open = false;
        }
        draw(ui, close.center(), Icon::Close, dim(ui));
        rule(ui, bar, line(ui));
        rule(ui, strip(bar, 0., w + 71.), accent(ui));
    }

    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        state: &State,
        web: &mac::Web,
        was_editing: bool,
    ) {
        let w = if bar.width() < 370. { 25. } else { 29. };
        let tool = |offset: f32, name: &str, g: Glyph, enabled: bool, selected: bool| {
            let x = if offset < 0. {
                bar.width() - 5. + offset * w
            } else {
                5. + offset * w
            };
            let rect = strip(bar, x, w);
            let clicked = enabled && press(ui, rect, name, selected);
            let ink = if selected {
                text(ui)
            } else if enabled {
                dim(ui)
            } else {
                dim(ui).gamma_multiply(0.45)
            };
            glyph(ui, rect.center(), g, ink);
            clicked
        };
        let loaded = self.url.starts_with("https://") || self.url.starts_with("http://");
        if tool(0., "Back", Glyph::Back, state.back, false) {
            web.act("back", "");
        }
        if tool(1., "Forward", Glyph::Forward, state.forward, false) {
            web.act("forward", "");
        }
        if state.busy || self.requested.is_some() {
            if tool(2., "Stop loading", Glyph::Cancel, true, false) {
                self.requested = None;
                if let Some(t) = &mut self.ssh {
                    t.cancel();
                }
                web.act("stop", "");
            }
        } else if tool(2., "Reload", Glyph::Reload, true, false) {
            if loaded {
                web.act("reload", "");
            } else {
                self.go();
            }
        }
        if tool(
            -3.,
            if state.picking {
                "Cancel pick"
            } else {
                "Comment on an element"
            },
            Glyph::Comment,
            loaded && !state.busy,
            state.picking,
        ) {
            self.dismiss_comment();
            web.act(if state.picking { "cancel" } else { "pick" }, "");
        }
        if tool(
            -2.,
            "Screenshot as evidence",
            Glyph::Camera,
            loaded && !state.busy,
            false,
        ) {
            web.act("capture", "");
        }
        if tool(-1., "Developer tools", Glyph::Tools, true, self.tools) {
            self.tools = !self.tools;
            web.act("tools", if self.tools { "1" } else { "0" });
        }
        let field = strip(bar, 8. + 3. * w, bar.width() - 16. - 6. * w).shrink2(vec2(0., 2.));
        if field.width() > 12. {
            if state.picking {
                label(
                    ui,
                    field.shrink2(vec2(6., 0.)),
                    "Click an element in the page",
                    gold(ui),
                );
            } else {
                self.address_field(ui, field, was_editing);
            }
        }
        rule(ui, bar, line(ui));
    }

    fn address_field(&mut self, ui: &mut Ui, field: Rect, was_editing: bool) {
        let id = ui.scope_id().with("page-address");
        let focused = self.focus_address || ui.memory(|m| m.has_focus(id));
        let border = if focused {
            accent(ui)
        } else {
            colour(ui, 0x383a3d, 0xc3c8d6)
        };
        ui.painter().rect(
            field,
            6.,
            colour(ui, 0x0d0e11, 0xffffff),
            Stroke::new(1., border),
            StrokeKind::Inside,
        );
        let mut inner = field.shrink2(vec2(9., 0.));
        if focused {
            let edit = ui.place(
                inner,
                crate::style::single_line(&mut self.address)
                    .id(id)
                    .desired_width(inner.width())
                    .frame(egui::Frame::NONE)
                    .hint_text("Enter a page address"),
            );
            if std::mem::take(&mut self.focus_address) {
                edit.request_focus();
            }
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            self.editing = edit.has_focus() || (was_editing && enter);
            if enter {
                self.go();
            } else if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.address = self.url.clone();
            }
        } else {
            let hit = ui
                .interact(field, id.with("display"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::Text);
            if hit.clicked() {
                self.focus_address = true;
                self.editing = true;
                ui.ctx().request_repaint();
            }
            if self.address.is_empty() {
                label(ui, inner, "Enter a page address", dim(ui));
                return;
            }
            if self.address.starts_with("https://") {
                glyph(ui, inner.left_center() + vec2(5., 0.), Glyph::Lock, dim(ui));
                inner.min.x += 18.;
            }
            let shown = self
                .address
                .split_once("://")
                .map_or(self.address.as_str(), |(_, s)| s);
            let (host, path) = shown.split_at(shown.find(['/', '?', '#']).unwrap_or(shown.len()));
            let length = label(ui, inner, host, dim(ui));
            inner.min.x += length + 4.;
            label(ui, inner, path, text(ui));
            hit.on_hover_text(&self.address);
        }
    }

    pub(super) fn driving(
        &mut self,
        ui: &Ui,
        bar: Rect,
        web: &mac::Web,
        out: &mut Vec<WireCommand>,
    ) {
        ui.painter()
            .rect_filled(bar, 0., colour(ui, 0x2a2828, 0xfff4da));
        let (action, owner) = if self.taken {
            ("Let agent drive", "You have control".into())
        } else {
            (
                "Take over",
                format!(
                    "{} is driving this page",
                    self.driver.as_deref().unwrap_or("An agent")
                ),
            )
        };
        let width = if self.taken { 116. } else { 90. };
        let button = strip(bar, bar.width() - width - 6., width);
        let pressed = press(ui, button, action, false);
        ui.painter().text(
            button.center(),
            Align2::CENTER_CENTER,
            action,
            FontId::proportional(13.),
            text(ui),
        );
        star(ui, bar.left_center() + vec2(17., 0.), gold(ui));
        let mut space = strip(bar, 32., bar.width() - width - 44.);
        space.min.x += label(ui, space, &owner, text(ui)) + 8.;
        if !self.taken && space.width() > 48. {
            label(
                ui,
                space,
                if self.requested.is_some() {
                    "· forwarding port"
                } else if web_busy(self) {
                    "· opening page"
                } else {
                    "· opened page"
                },
                dim(ui),
            );
        }
        if pressed {
            if self.taken {
                self.taken = false;
                out.push(WireCommand::BrowserTaken(false));
            } else {
                self.take(out);
                web.act("stop", "");
            }
        }
        rule(ui, bar, line(ui));
    }
}

fn web_busy(browser: &Browser) -> bool {
    browser.url.is_empty() || browser.url == "about:blank"
}
