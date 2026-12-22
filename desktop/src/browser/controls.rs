//! Browser controls use the same Inter type, icons and keyboard focus as
//! Desktop. The rectangle left between the controls belongs to Chromium.
use super::{Browser, State, mac};
use crate::chrome::{Icon, draw};
use cellix_wire::WireCommand;
use egui::{Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Debug)]
enum OptionAction {
    Find,
    Zoom(i32),
    Extensions,
    Clear,
    Forget,
}

pub(super) const ROW: f32 = 34.;

pub(super) fn colour(ui: &Ui, dark: u32, light: u32) -> Color32 {
    let [_, r, g, b] = if ui.visuals().dark_mode { dark } else { light }.to_be_bytes();
    Color32::from_rgb(r, g, b)
}
pub(super) fn text(ui: &Ui) -> Color32 {
    colour(ui, 0xeeeeef, 0x2a2d42)
}
pub(super) fn agent_ink(ui: &Ui) -> Color32 {
    colour(ui, 0xc39afa, 0x7937b4)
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
            area.shrink2(vec2(3., 5.5)),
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
    Extensions,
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
        Glyph::Extensions => {
            shape(&[
                (-6., -5.),
                (-2., -5.),
                (-2., -7.),
                (0., -8.),
                (2., -7.),
                (2., -5.),
                (6., -5.),
                (6., -1.),
                (8., -1.),
                (9., 1.),
                (8., 3.),
                (6., 3.),
                (6., 6.),
                (2., 6.),
                (2., 4.),
                (0., 3.),
                (-2., 4.),
                (-2., 6.),
                (-6., 6.),
                (-6., 2.),
                (-4., 2.),
                (-3., 0.),
                (-4., -2.),
                (-6., -2.),
                (-6., -5.),
            ]);
        }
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
    pub(super) fn tabs(&mut self, ui: &Ui, bar: Rect, out: &mut Vec<WireCommand>) {
        let room = (bar.width() - 128.).max(60.);
        let count = self.others.len() + 1;
        let capacity = ((room / 112.) as usize).max(1);
        let clipped = count > capacity;
        let visible = count.min(capacity);
        let start = (self.index + 1).saturating_sub(visible);
        let available = room - if clipped { 48. } else { 0. };
        let equal = (available / visible as f32).min(202.);
        // Prefer a complete active title. Take only the space it needs
        // and leave a usable close target on every other visible tab.
        let desired = ui
            .painter()
            .layout_no_wrap(self.title.clone(), FontId::proportional(13.), text(ui))
            .size()
            .x
            + 56.;
        let spare = (equal - 106.).max(0.) * (visible - 1) as f32;
        let active = desired.min(202.).clamp(equal, equal + spare);
        let inactive = ((available - active) / (visible - 1).max(1) as f32).min(202.);
        let mut x = 5.;
        let mut select = None;
        let mut close = None;
        if clipped {
            let r = strip(bar, x, 24.);
            if press(ui, r, "Previous tab", false) {
                select = Some((self.index + count - 1) % count);
            }
            draw(ui, r.center(), Icon::Back, dim(ui));
            x += 24.;
        }
        for (i, p) in self.pages().enumerate().skip(start).take(visible) {
            let selected = i == self.index;
            let width = if selected { active } else { inactive };
            let name = if !p.title.is_empty() {
                p.title.as_str()
            } else if !p.address.is_empty() {
                p.address
                    .split_once("://")
                    .map_or(p.address.as_str(), |(_, s)| {
                        s.split('/').next().unwrap_or(s)
                    })
            } else {
                "New tab"
            };
            let rect = strip(bar, x, width).shrink2(vec2(1., 2.));
            let hit = ui
                .interact(
                    strip(bar, x, width - 24.),
                    ui.scope_id().with(("select", p.id)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if p.address.is_empty() {
                    name
                } else {
                    &p.address
                });
            if hit.clicked() {
                select = Some(i);
            }
            if hit.middle_clicked() {
                close = Some(i);
            }
            if selected || hit.hovered() {
                ui.painter().rect_filled(
                    rect,
                    6.,
                    if selected {
                        colour(ui, 0x37393e, 0xe5e8f0)
                    } else {
                        colour(ui, 0x27292d, 0xf2f3f8)
                    },
                );
            }
            let ink = if selected { text(ui) } else { dim(ui) };
            let mark = bar.left_center() + vec2(x + 15., 0.);
            if let Some(icon) = &p.icon {
                ui.painter().image(
                    icon.id(),
                    Rect::from_center_size(mark, vec2(15., 15.)),
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            } else {
                let pen = Stroke::new(1.1, dim(ui));
                ui.painter().circle_stroke(mark, 5.7, pen);
                ui.painter()
                    .line_segment([mark - vec2(5., 0.), mark + vec2(5., 0.)], pen);
                ui.painter().add(egui::epaint::EllipseShape::stroke(
                    mark,
                    vec2(2.6, 5.6),
                    pen,
                ));
            }
            if p.driver.is_some() && !self.taken {
                let badge = mark + vec2(4.5, 4.5);
                ui.painter()
                    .circle_filled(badge, 4.5, colour(ui, 0x27292d, 0xf2f3f8));
                ui.painter().circle_filled(badge, 3.2, agent_ink(ui));
            }
            label(ui, strip(bar, x + 28., width - 54.), name, ink);
            let r = strip(bar, x + width - 25., 24.);
            if press(ui, r, &format!("Close tab {}", p.id), false) {
                close = Some(i);
            }
            draw(ui, r.center(), Icon::Close, dim(ui));
            x += width;
        }
        if clipped {
            let r = strip(bar, x, 24.);
            if press(ui, r, "Next tab", false) {
                select = Some((self.index + 1) % count);
            }
            draw(ui, r.center(), Icon::Next, dim(ui));
            x += 24.;
        }
        let add = strip(bar, x, 28.);
        let right = bar.width();
        let menu = strip(bar, right - 91., 29.);
        let expand = strip(bar, right - 62., 29.);
        let hide = strip(bar, right - 33., 29.);
        if press(ui, add, "New tab  ⌘T", false) {
            self.new_tab();
        }
        draw(ui, add.center(), Icon::Plus, dim(ui));
        if press(ui, menu, "Browser options", self.options) {
            self.options = !self.options;
        }
        for y in [-4., 0., 4.] {
            ui.painter()
                .circle_filled(menu.center() + vec2(0., y), 1.25, dim(ui));
        }
        if press(
            ui,
            expand,
            if self.expanded {
                "Restore split"
            } else {
                "Expand browser"
            },
            false,
        ) {
            self.expanded = !self.expanded;
        }
        draw(
            ui,
            expand.center(),
            if self.expanded {
                Icon::Split
            } else {
                Icon::Focus
            },
            dim(ui),
        );
        if press(ui, hide, "Hide browser  ⇧⌘B", false) {
            self.toggle();
        }
        draw(ui, hide.center(), Icon::Close, dim(ui));
        if let Some(i) = close {
            self.close_tab(i, out);
        } else if let Some(i) = select {
            self.select(i);
        }
    }

    pub(super) fn zoom_by(&mut self, web: &mac::Web, step: i32) {
        self.zoom = if step == 0 {
            0
        } else {
            (self.zoom + step).clamp(-5, 10)
        };
        web.act("zoom", &(100 + 10 * self.zoom).to_string());
    }

    pub(super) fn options_bar(&mut self, ui: &Ui, bar: Rect, web: &mac::Web) -> f32 {
        let (choice, bottom) = self.options_choice(ui, bar);
        match choice {
            Some(OptionAction::Find) => {
                self.start_find();
                self.options = false;
            }
            Some(OptionAction::Zoom(step)) => self.zoom_by(web, step),
            Some(OptionAction::Extensions) if !self.profile.is_empty() => {
                self.extensions_note = !self.extensions_note;
            }
            Some(OptionAction::Extensions) => {
                web.act("extensions", "");
                self.options = false;
            }
            Some(OptionAction::Clear) => web.act("clear", ""),
            Some(OptionAction::Forget) => {
                self.forget_grants();
                self.options = false;
            }
            None => (),
        }
        bottom
    }

    fn options_choice(&self, ui: &Ui, bar: Rect) -> (Option<OptionAction>, f32) {
        use OptionAction::*;
        let mut choice = None;
        let mut line_box = bar;
        let mut left = 4.;
        const RESET_WIDTH: f32 = 100.;
        for (action, width, title, hint) in [
            (Find, 54., "Find", "Find in page  ⌘F"),
            (Zoom(-1), 32., "−", "Zoom out  ⌘−"),
            (
                Zoom(0),
                52.,
                &format!("{}%", 100 + 10 * self.zoom),
                "Actual size  ⌘0",
            ),
            (Zoom(1), 32., "+", "Zoom in  ⌘+"),
            (
                Extensions,
                96.,
                "Extensions",
                if self.profile.is_empty() {
                    "Manage local Chrome extensions · Developer mode → Load unpacked"
                } else {
                    "Why extensions are off in this workspace"
                },
            ),
            (
                Clear,
                108.,
                "Clear site data",
                "Clear this profile’s browsing data…",
            ),
            (
                Forget,
                RESET_WIDTH,
                "Reset access",
                "Forget all site permissions for this profile",
            ),
        ] {
            // Keep the two reset actions together on a narrow pane.
            let needed = if action == Clear {
                width + RESET_WIDTH
            } else {
                width
            };
            if left > 4. && left + needed > bar.width() - 4. {
                line_box = row(bar, line_box.bottom());
                left = if action == Clear { 8. } else { 4. };
            }
            let r = strip(line_box, left, width);
            if press(ui, r, hint, false) {
                choice = Some(action);
            }
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                title,
                FontId::proportional(13.),
                text(ui),
            );
            left += width;
        }
        rule(ui, line_box, line(ui));
        if !self.profile.is_empty() && self.extensions_note {
            let note = Rect::from_min_size(
                pos2(bar.left(), line_box.bottom()),
                vec2(bar.width(), 2. * ROW),
            );
            let mut job = egui::text::LayoutJob::simple(
                self.extensions_notice(),
                FontId::proportional(13.),
                dim(ui),
                (note.width() - 24.).max(10.),
            );
            job.wrap.max_rows = 3;
            let galley = ui.painter().layout_job(job);
            ui.painter().with_clip_rect(note).galley(
                note.left_center() + vec2(12., -galley.size().y / 2.),
                galley,
                dim(ui),
            );
            rule(ui, note, line(ui));
            return (choice, note.bottom());
        }
        (choice, line_box.bottom())
    }

    pub(super) fn extensions_notice(&self) -> String {
        let machine = if self.machine.is_empty() {
            "this machine"
        } else {
            &self.machine
        };
        format!(
            "Extensions run in this Mac’s own workspaces. For {machine}, browsing data stays on that machine, and Chromium can’t run extensions there without keeping their data on this Mac."
        )
    }

    pub(super) fn find_bar(&mut self, ui: &mut Ui, bar: Rect, web: &mac::Web, state: &State) {
        let w = bar.width();
        let field = strip(bar, 10., w - 184.).shrink2(vec2(0., 4.));
        let edit = ui.place(
            field,
            crate::style::single_line(&mut self.query)
                .desired_width(field.width())
                .hint_text("Find in page"),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if std::mem::take(&mut self.focus_find) || enter {
            edit.request_focus();
        }
        self.editing |= edit.has_focus() || enter;
        if edit.changed() {
            web.act("find", &self.query);
        }
        if let Some(found) = state.found
            && !self.query.is_empty()
        {
            let summary = match (found, state.ordinal, state.matches) {
                (false, _, _) => "No match".into(),
                (true, 0, 1) => "1 match".into(),
                (true, 0, n) => format!("{n} matches"),
                (true, i, n) => format!("{i} of {n}"),
            };
            label(ui, strip(bar, w - 164., 70.), &summary, dim(ui));
        }
        for (j, name, icon) in [
            (3, "Previous match", Icon::Back),
            (2, "Next match", Icon::Next),
            (1, "Close find", Icon::Close),
        ] {
            let r = strip(bar, w - 5. - j as f32 * 29., 29.);
            let keyboard = if j == 1 {
                ui.input(|i| i.key_pressed(Key::Escape))
            } else {
                enter && ui.input(|i| i.modifiers.shift) == (j == 3)
            };
            if press(ui, r, name, false) || keyboard {
                if j == 1 {
                    self.finding = false;
                    web.act("find", "");
                } else {
                    web.act(if j == 2 { "next" } else { "previous" }, &self.query);
                }
            }
            if j == 3 {
                glyph(ui, r.center(), Glyph::Back, dim(ui));
            } else {
                draw(ui, r.center(), icon, dim(ui));
            }
        }
        rule(ui, bar, line(ui));
    }

    pub(super) fn error_page(&mut self, ui: &Ui, page: Rect) {
        let top = page.top() + (page.height() - 120.).max(0.) * 0.39;
        let wide = page.shrink2(vec2(24., 0.));
        let title = row(wide, top);
        label(ui, title, "Couldn’t open this page", text(ui));
        let reason = row(wide, title.bottom());
        let blocked = self.note == "ERR_UNSAFE_PORT";
        let explanation = if blocked {
            "Chromium blocks this port. Use another port."
        } else {
            &self.note
        };
        label(ui, reason, explanation, dim(ui));
        ui.interact(reason, ui.scope_id().with("reason"), Sense::hover())
            .on_hover_text(&self.note);
        let retry = strip(row(wide, reason.bottom() + 10.), 0., 90.);
        let action = if blocked { "Edit address" } else { "Try again" };
        if press(ui, retry, action, true) {
            if blocked {
                self.focus_address = true;
            } else {
                self.go();
            }
        }
        ui.painter().text(
            retry.center(),
            Align2::CENTER_CENTER,
            action,
            FontId::proportional(13.),
            text(ui),
        );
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
        let history = ui.input(|i| {
            i.pointer
                .interact_pos()
                .filter(|_| i.pointer.secondary_clicked())
        });
        if let Some(point) = history {
            for (enabled, offset, step) in [(state.back, 0., "-1"), (state.forward, 1., "1")] {
                if enabled && strip(bar, 5. + w * offset, w).contains(point) {
                    web.act("history", step);
                }
            }
        }
        if tool(0., "Back", Glyph::Back, state.back, false) {
            web.act("back", "");
        }
        if tool(1., "Forward", Glyph::Forward, state.forward, false) {
            web.act("forward", "");
        }
        if shows_stop(state, self.requested.is_some()) {
            if tool(2., "Stop loading", Glyph::Cancel, true, false) {
                self.interrupt("The person stopped loading");
                self.requested = None;
                if let Some(t) = &mut self.ssh {
                    t.cancel();
                }
                web.act("stop", "");
            }
        } else if tool(2., "Reload", Glyph::Reload, !web_busy(self), false) {
            if loaded && !self.failed {
                web.act(
                    if ui.input(|i| i.modifiers.shift) {
                        "hard-reload"
                    } else {
                        "reload"
                    },
                    "",
                );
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
        let mut tools = 6.;
        tools += 1.;
        if self.profile.is_empty() {
            if tool(
                -4.,
                "Extensions",
                Glyph::Extensions,
                true,
                self.extensions.open,
            ) {
                self.extensions.open = !self.extensions.open;
                self.options = false;
            }
        } else if tool(
            -4.,
            "Extensions are off in this workspace",
            Glyph::Extensions,
            true,
            self.options && self.extensions_note,
        ) {
            self.extensions_note = !(self.options && self.extensions_note);
            self.options = self.extensions_note;
        }
        let field = strip(bar, 8. + 3. * w, bar.width() - 16. - tools * w).shrink2(vec2(0., 5.));
        if field.width() > 12. {
            if state.picking {
                label(
                    ui,
                    field.shrink2(vec2(6., 0.)),
                    "Click an element in the page",
                    gold(ui),
                );
            } else {
                self.address_field(ui, field, was_editing, state);
                if let Some((from, to)) = loading_line(field, state) {
                    ui.painter()
                        .hline(from..=to, field.bottom(), Stroke::new(1.7, accent(ui)));
                }
            }
        }
        rule(ui, bar, line(ui));
    }

    fn address_field(&mut self, ui: &mut Ui, field: Rect, was_editing: bool, state: &State) {
        let id = ui.scope_id().with("page-address");
        let focused = self.focus_address || ui.memory(|m| m.has_focus(id));
        let border = if focused {
            accent(ui)
        } else {
            colour(ui, 0x303236, 0xedf0f3)
        };
        ui.painter().rect(
            field,
            14.,
            colour(ui, 0x2c2e31, 0xf2f3f6),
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
                use egui::text::{CCursor, CCursorRange};
                edit.request_focus();
                let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(self.address.chars().count()),
                )));
                state.store(ui.ctx(), id);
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
            if state.secure
                && self.address.starts_with("https://")
                && self.address == state.url
                && !state.busy
                && !self.failed
            {
                hit.clone().on_hover_text("Secure connection");
                glyph(ui, inner.left_center() + vec2(5., 0.), Glyph::Lock, dim(ui));
                inner.min.x += 18.;
            } else {
                draw(ui, inner.left_center() + vec2(6., 0.), Icon::Info, dim(ui));
                inner.min.x += 18.;
            }
            let shown = self
                .address
                .split_once("://")
                .map_or(self.address.as_str(), |(_, s)| s);
            let (host, path) = shown.split_at(shown.find(['/', '?', '#']).unwrap_or(shown.len()));
            let size = ui
                .painter()
                .layout_no_wrap(shown.to_string(), FontId::proportional(13.), text(ui))
                .size();
            inner.min.x += ((inner.width() - size.x) / 2.).max(0.);
            let length = label(ui, inner, host, text(ui));
            inner.min.x += length;
            label(ui, inner, path, dim(ui));
            hit.on_hover_text(&self.address);
        }
    }

    pub(super) fn driving(&mut self, ui: &Ui, bar: Rect, out: &mut Vec<WireCommand>) -> bool {
        let driving = !self.taken;
        let ink = if driving { agent_ink(ui) } else { dim(ui) };
        ui.painter().rect_filled(
            bar,
            0.,
            if driving {
                colour(ui, 0x282334, 0xf5effe)
            } else {
                colour(ui, 0x25282c, 0xf2f4f8)
            },
        );
        let (action, owner) = if self.taken {
            ("Let agent drive", "You have control".into())
        } else {
            (
                "Take over",
                format!(
                    "{} is driving",
                    self.driver.as_deref().unwrap_or("An agent")
                ),
            )
        };
        let width = if self.taken { 116. } else { 82. };
        let button = strip(bar, bar.width() - width - 6., width);
        let pressed = press(ui, button, action, false);
        ui.painter().text(
            button.center(),
            Align2::CENTER_CENTER,
            action,
            FontId::proportional(13.),
            text(ui),
        );
        let stop = strip(bar, button.left() - bar.left() - 60., 56.);
        let stopped = driving && press(ui, stop, "Stop", false);
        if driving {
            let square = Rect::from_center_size(stop.center() - vec2(17., 0.), vec2(8., 8.));
            ui.painter().rect_filled(square, 1.5, ink);
            ui.painter().text(
                stop.center() + vec2(6., 0.),
                Align2::CENTER_CENTER,
                "Stop",
                FontId::proportional(13.),
                ink,
            );
        }
        star(ui, bar.left_center() + vec2(16., 0.), ink);
        let mut space = strip(
            bar,
            30.,
            bar.width() - width - if driving { 102. } else { 42. },
        );
        space.min.x += label(ui, space, &owner, text(ui)) + 8.;
        if !self.taken && space.width() > 48. {
            label(
                ui,
                space,
                if !self.activity.is_empty() {
                    &self.activity
                } else if self.requested.is_some() && self.ssh.is_some() {
                    "· forwarding port"
                } else if web_busy(self) {
                    "· opening page"
                } else if self.pending.is_some() {
                    "· working"
                } else {
                    "· opened page"
                },
                dim(ui),
            );
        }
        let halt = driving && (pressed || stopped);
        if halt {
            self.take(out);
            if stopped {
                for page in self.others.iter_mut().chain([&mut self.page]) {
                    page.once = None;
                }
            }
        } else if pressed {
            self.taken = false;
            out.push(WireCommand::BrowserTaken(false));
        }
        rule(ui, bar, line(ui));
        halt
    }
}

/// The strip shown while the tab is emulating something for a check, so the person never
/// mistakes a narrowed or darkened page for the real one. True when Clear is pressed.
pub(super) fn emulation_bar(
    ui: &Ui,
    bar: Rect,
    summary: &str,
    phone: bool,
    clearing: bool,
) -> bool {
    ui.painter()
        .rect_filled(bar, 0., colour(ui, 0x25282c, 0xf2f4f8));
    let width = 64.;
    let button = strip(bar, bar.width() - width - 6., width);
    // While the reset is on its way there is nothing to press.
    let cleared = !clearing && press(ui, button, "Clear emulation", false);
    if !clearing && ui.rect_contains_pointer(button) {
        ui.painter().rect_filled(
            button.shrink2(vec2(0., 3.)),
            4.,
            colour(ui, 0x33373d, 0xe3e7ef),
        );
    }
    // Ends where "Take over" does on the bar above.
    ui.painter().text(
        pos2(bar.right() - 17., button.center().y),
        Align2::RIGHT_CENTER,
        if clearing { "Clearing…" } else { "Clear" },
        FontId::proportional(13.),
        if clearing { dim(ui) } else { accent(ui) },
    );
    // A small phone outline where the bar above has its star, and the words start where its do.
    if phone {
        let outline = Rect::from_center_size(bar.left_center() + vec2(16., 0.), vec2(7., 11.));
        ui.painter()
            .rect_stroke(outline, 1.5, Stroke::new(1.2, dim(ui)), StrokeKind::Inside);
    }
    let mut space = strip(bar, 30., bar.width() - width - 58.);
    let words = if clearing {
        "Clearing emulation"
    } else {
        "Emulating"
    };
    space.min.x += label(ui, space, words, dim(ui)) + 5.;
    label(ui, space, summary, text(ui));
    rule(ui, bar, line(ui));
    cleared
}

fn web_busy(browser: &Browser) -> bool {
    browser.url.is_empty() || browser.url == "about:blank"
}

/// Whether the toolbar offers Stop where it offers Reload: a page is loading, or one has been
/// asked for. A new tab that was asked for nothing is idle, however long an agent's action must
/// wait before it takes the tab's blank page for its own (`State::first`).
fn shows_stop(state: &State, requested: bool) -> bool {
    state.busy || requested
}

/// The corner radius of the address field, in points.
const FIELD_RADIUS: f32 = 14.;

/// Where the loading line runs along the address field's foot, from and to, in points: inside
/// the field's straight part, between where its round ends begin, so it never sticks out past a
/// corner. Nothing while nothing is loading, or before there's any progress.
fn loading_line(field: Rect, state: &State) -> Option<(f32, f32)> {
    if !state.busy || state.progress <= 0. {
        return None;
    }
    let (left, right) = (field.left() + FIELD_RADIUS, field.right() - FIELD_RADIUS);
    (right > left).then(|| (left, left + (right - left) * state.progress.min(1.)))
}

#[cfg(test)]
pub(crate) mod loading_tests {
    use super::*;

    /// What the page reports for a tab that was asked for nothing: the guard against taking its
    /// blank page for an answer is up, and nothing is loading. It showed Stop and a line across
    /// the whole address, and repainted every 50 ms, for as long as the tab stood empty.
    fn empty_tab() -> State {
        serde_json::from_str(r#"{"busy":false,"first":true,"progress":1.0,"url":""}"#).unwrap()
    }

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_idle_tab() {
        let state = empty_tab();
        assert!(!shows_stop(&state, false), "Reload, not Stop");
        assert!(loading_line(Rect::from_min_size(Pos2::ZERO, vec2(300., 32.)), &state).is_none());
        assert!(
            state.waiting(),
            "an agent never takes the blank page for its answer"
        );
        // Something asked for is loading, whatever the page says yet.
        assert!(shows_stop(&state, true));
    }

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_loading_line() {
        let state: State = serde_json::from_str(r#"{"busy":true,"progress":0.5}"#).unwrap();
        assert!(shows_stop(&state, false));
        let field = Rect::from_min_size(pos2(100., 10.), vec2(300., 32.));
        let (from, to) = loading_line(field, &state).unwrap();
        assert_eq!(
            from,
            100. + FIELD_RADIUS,
            "it starts where the round end ends"
        );
        assert!(
            to > from && to < field.right() - FIELD_RADIUS,
            "half way along: {to}"
        );
        for done in [0.99_f32, 1.0, 1.5] {
            let state = State {
                busy: true,
                progress: done,
                ..State::default()
            };
            let (_, to) = loading_line(field, &state).unwrap();
            assert!(
                to <= field.right() - FIELD_RADIUS,
                "{done}: {to} runs past the straight part"
            );
        }
        let none = State {
            busy: true,
            progress: 0.,
            ..State::default()
        };
        assert!(loading_line(field, &none).is_none(), "no progress, no line");
    }
}

#[cfg(test)]
pub(crate) fn check_stop() {
    use cellix_wire::browser::{Action, Task, Verb};
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};
    let ctx = Context::default();
    crate::style::install(&ctx);
    let mut b = Browser::default();
    b.new_tab();
    b.url = "http://localhost:5173/".into();
    b.once = Some(cellix_wire::browser::site(&b.url).unwrap());
    let mut sent = Vec::new();
    let task = Task {
        id: 1,
        driver: "Test".into(),
        action: Action {
            tab: None,
            verb: Verb::Read,
        },
    };
    let press = |b: &mut Browser, sent: &mut Vec<WireCommand>, label: &str| {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(420., 28.));
        let paint = |b: &mut Browser, sent: &mut Vec<WireCommand>, events| {
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ui| {
                    b.driving(ui, area, sent);
                },
            );
            frame.textures_delta.clear();
            frame.shapes
        };
        paint(b, sent, vec![]);
        let pos = paint(b, sent, vec![])
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{label} missing"));
        paint(b, sent, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            paint(
                b,
                sent,
                vec![Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
    };
    for action in ["Take over", "Stop"] {
        assert!(b.start(task.clone()).is_none());
        assert!(!b.asking());
        press(&mut b, &mut sent, action);
        assert!(b.taken());
        assert!(matches!(sent.pop(), Some(WireCommand::BrowserTaken(true))));
        assert!(matches!(
            b.replies().as_slice(),
            [WireCommand::BrowserAnswer { result: Err(_), .. }]
        ));
        assert!(matches!(
            b.start(task.clone()),
            Some(WireCommand::BrowserAnswer { result: Err(_), .. })
        ));
        press(&mut b, &mut sent, "Let agent drive");
        assert!(!b.taken());
        assert!(matches!(sent.pop(), Some(WireCommand::BrowserTaken(false))));
    }
    assert!(b.start(task).is_none());
    assert!(b.asking(), "Stop must also end a one-document grant");
}

#[cfg(test)]
pub(crate) fn check_extensions() {
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};
    let ctx = Context::default();
    crate::style::install(&ctx);
    let mut b = Browser::default();
    for width in [410., 650.] {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(width, ROW * 2.));
        let paint = |b: &Browser, events| {
            let mut action = None;
            let mut bottom = 0.;
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    (action, bottom) = b.options_choice(ui, row(screen, 0.));
                },
            );
            frame.textures_delta.clear();
            let button = frame.shapes.into_iter().find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == "Extensions" => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            });
            (action, button, bottom)
        };
        b.profile.clear();
        paint(&b, vec![]);
        let (_, button, bottom) = paint(&b, vec![]);
        assert_eq!(bottom, if width < 480. { 2. * ROW } else { ROW });
        let pos = button.expect("local profile has the manager");
        paint(&b, vec![Event::PointerMoved(pos)]);
        let click = |b: &Browser| {
            paint(
                b,
                [true, false]
                    .into_iter()
                    .map(|pressed| Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    })
                    .collect(),
            )
        };
        assert_eq!(click(&b).0, Some(OptionAction::Extensions));
        b.profile = "SSH".into();
        b.machine = "dev".into();
        // A remote workspace still shows the button; it explains, never opens the manager.
        assert!(paint(&b, vec![]).1.is_some());
        assert!(
            b.extensions_notice()
                .contains("For dev, browsing data stays on that machine")
        );
        let closed = paint(&b, vec![]).2;
        b.extensions_note = true;
        assert_eq!(
            paint(&b, vec![]).2,
            closed + 2. * ROW,
            "the notice takes its own rows"
        );
        b.extensions_note = false;
    }
}

#[cfg(test)]
pub(crate) mod emulation_tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput, Shape};

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_emulated_tab() {
        let ctx = Context::default();
        crate::style::install(&ctx);
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(420., 28.));
        let frame = |events| {
            let mut cleared = false;
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(bar),
                    events,
                    ..Default::default()
                },
                |ui| cleared = emulation_bar(ui, bar, "390×844 · dark", true, false),
            );
            out.textures_delta.clear();
            let words: String = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("|");
            (cleared, words)
        };
        let (cleared, words) = frame(vec![]);
        assert!(!cleared);
        assert!(words.contains("Emulating"), "{words}");
        assert!(words.contains("390×844 · dark"), "{words}");
        assert!(words.contains("Clear"), "{words}");
        let at = pos2(bar.right() - 38., 14.);
        frame(vec![Event::PointerMoved(at)]);
        let mut cleared = false;
        for pressed in [true, false] {
            cleared |= frame(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }])
            .0;
        }
        assert!(cleared, "one press on Clear");
    }

    #[test]
    fn a_clear_that_stops_an_action_says_so() {
        let mut b = Browser::default();
        b.cleared(false);
        assert!(b.note.is_empty(), "nothing was running");
        b.cleared(true);
        assert_eq!(b.note, "Cleared; the agent's action was stopped");
    }

    /// Run by its name from `crate::tests`, as this module is built only on macOS.
    pub(crate) fn check_clearing_strip() {
        let ctx = Context::default();
        crate::style::install(&ctx);
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(420., 28.));
        let at = pos2(bar.right() - 38., 14.);
        let mut pressed = false;
        let mut words = String::new();
        for events in [
            vec![Event::PointerMoved(at)],
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            }],
        ] {
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(bar),
                    events,
                    ..Default::default()
                },
                |ui| pressed |= emulation_bar(ui, bar, "", false, true),
            );
            out.textures_delta.clear();
            words = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("|");
        }
        assert!(words.contains("Clearing"), "{words}");
        assert!(
            !words.contains("|Clear|") && !words.ends_with("|Clear"),
            "{words}"
        );
        assert!(!pressed, "nothing to press while the reset is on its way");
    }
}
