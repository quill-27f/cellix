use super::*;
use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, vec2};

type SidebarGroups = std::collections::BTreeMap<(u8, String), Vec<(Bookmark, Option<usize>)>>;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Compass,
    Gauge,
    Split,
    Sidebar,
    Search,
    Bell,
    Plus,
    Settings,
    Terminal,
    Folder,
    Code,
    Laptop,
    Server,
    Focus,
    Close,
    Info,
    Next,
    Back,
}

/// The small down arrow beside a button that opens a menu.
pub(super) fn caret(ui: &Ui, center: Pos2, ink: Color32) {
    let stroke = Stroke::new(1.45, ink);
    ui.painter().add(egui::Shape::line(
        vec![
            center + vec2(-3.5, -1.5),
            center + vec2(0., 2.),
            center + vec2(3.5, -1.5),
        ],
        stroke,
    ));
}

pub(super) fn draw(ui: &Ui, center: Pos2, icon: Icon, ink: Color32) {
    let p = ui.painter();
    let stroke = Stroke::new(1.45, ink);
    let at = |x, y| center + vec2(x, y);
    let line = |points: &[(f32, f32)]| {
        p.add(egui::Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            stroke,
        ));
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(at(x, y), vec2(w, h)),
            1.8,
            stroke,
            StrokeKind::Middle,
        );
    };
    match icon {
        Icon::Gauge => {
            line(&[
                (-7., 4.),
                (-6.5, -0.5),
                (-3.5, -4.),
                (0., -5.),
                (3.5, -4.),
                (6.5, -0.5),
                (7., 4.),
            ]);
            line(&[(0., 3.), (3.5, -1.5)]);
        }
        Icon::Compass => {
            p.circle_stroke(center, 7., stroke);
            line(&[(-3., 3.), (-1., -1.), (3., -3.), (1., 1.), (-3., 3.)]);
        }
        Icon::Split => {
            frame(-7., -6., 14., 12.);
            line(&[(0., -6.), (0., 6.)]);
        }
        Icon::Sidebar => {
            frame(-7., -6., 14., 12.);
            line(&[(-2., -6.), (-2., 6.)]);
        }
        Icon::Search => {
            p.circle_stroke(at(-1., -1.), 5.3, stroke);
            line(&[(3., 3.), (7., 7.)]);
        }
        Icon::Bell => {
            line(&[
                (-7., 4.),
                (-5., 1.),
                (-5., -2.),
                (-4., -5.),
                (0., -7.),
                (4., -5.),
                (5., -2.),
                (5., 1.),
                (7., 4.),
                (-7., 4.),
            ]);
            line(&[(-2., 6.), (0., 7.), (2., 6.)]);
        }
        Icon::Settings => {
            p.circle_stroke(center, 5.6, stroke);
            p.circle_stroke(center, 2., stroke);
            for i in 0..8 {
                let v = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([center + v * 5.7, center + v * 7.7], Stroke::new(2., ink));
            }
        }
        Icon::Plus => {
            line(&[(-6., 0.), (6., 0.)]);
            line(&[(0., -6.), (0., 6.)]);
        }
        Icon::Terminal => {
            frame(-7., -6., 14., 12.);
            line(&[(-4., -3.), (-1., 0.), (-4., 3.)]);
            line(&[(0., 3.), (4., 3.)]);
        }
        Icon::Folder => {
            line(&[
                (-7., 5.),
                (-7., -5.),
                (-2., -5.),
                (0., -3.),
                (7., -3.),
                (7., 5.),
                (-7., 5.),
            ]);
        }
        Icon::Code => {
            line(&[(-4., -4.), (-8., 0.), (-4., 4.)]);
            line(&[(4., -4.), (8., 0.), (4., 4.)]);
            line(&[(1.5, -6.), (-1.5, 6.)]);
        }
        Icon::Laptop => {
            frame(-6., -5., 12., 9.);
            line(&[(-8., 6.), (8., 6.)]);
        }
        Icon::Server => {
            for y in [-6., 1.] {
                frame(-7., y, 14., 5.);
                p.circle_filled(at(-4., y + 2.5), 0.9, ink);
            }
        }
        Icon::Focus => {
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    line(&[(x * 2., y * 6.), (x * 6., y * 6.), (x * 6., y * 2.)]);
                }
            }
        }
        Icon::Close => {
            line(&[(-5., -5.), (5., 5.)]);
            line(&[(5., -5.), (-5., 5.)]);
        }
        Icon::Info => {
            p.circle_stroke(center, 7., stroke);
            p.circle_filled(at(0., -3.), 1., ink);
            line(&[(0., -0.5), (0., 4.)]);
        }
        Icon::Next => line(&[(-2., -4.), (2., 0.), (-2., 4.)]),
        Icon::Back => {
            line(&[(0., -6.), (-6., 0.), (0., 6.)]);
            line(&[(-6., 0.), (7., 0.)]);
        }
    }
}

pub(crate) fn accent(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(185, 162, 241)
    } else {
        Color32::from_rgb(96, 64, 159)
    }
}

pub(super) fn remove_button(ui: &Ui, center: Pos2, entry: &Bookmark) -> bool {
    let area = Rect::from_center_size(center, vec2(28., 30.));
    let id = ui.scope_id().with((
        "remove-workspace",
        entry.machine_key(),
        &entry.directory,
        &entry.name,
    ));
    let label = format!("Remove {} from Desktop", entry.name);
    let response = ui
        .interact(area, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let p = ui.painter();
    let ink = if response.hovered() || response.has_focus() {
        let color = ui.visuals().error_fg_color;
        p.rect_filled(area, 6., color.gamma_multiply(0.1));
        color
    } else {
        ui.visuals().weak_text_color()
    };
    let pen = Stroke::new(1.35, ink);
    let at = |x, y| center + vec2(x, y);
    p.line_segment([at(-6., -4.), at(6., -4.)], pen);
    p.line_segment([at(-2., -6.), at(2., -6.)], pen);
    p.line(
        vec![at(-4.5, -4.), at(-4., 6.), at(4., 6.), at(4.5, -4.)],
        pen,
    );
    for x in [-1.4, 1.4] {
        p.line_segment([at(x, -1.7), at(x, 3.8)], pen);
    }
    response.clicked()
}

/// What Retry on a workspace's row tries again.
enum RowRetry {
    Workspace(usize),
    Machine(Bookmark),
}

struct Pressed {
    left: f32,
    clicked: bool,
}

/// A spinner: an arc of one length going round, so any frame of it, as a
/// picture takes, still reads as a spinner.
pub(super) fn spinner(ui: &Ui, center: Pos2, radius: f32, ink: Color32) {
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(33));
    let start = ui.input(|i| i.time) * std::f64::consts::TAU * 0.8;
    let points = (0..=24)
        .map(|n| {
            let angle = (start + f64::from(n) / 24. * 4.4) as f32;
            center + radius * vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter().add(egui::Shape::line(
        points,
        Stroke::new((radius * 0.32).max(1.6), ink),
    ));
}

/// "Retry" in the accent, its right end where a row's state dot ends.
fn retry_button(ui: &Ui, right: Pos2, (entry, host): (&Bookmark, &str)) -> Pressed {
    let galley = ui
        .painter()
        .layout_no_wrap("Retry".into(), FontId::proportional(12.), accent(ui));
    let area = Rect::from_min_max(
        egui::pos2(right.x - galley.size().x - 8., right.y - 13.),
        egui::pos2(right.x + 8., right.y + 13.),
    );
    let label = format!("Retry connecting to {host}");
    let response = ui
        .interact(
            area,
            ui.scope_id().with((
                "retry-workspace",
                entry.machine_key(),
                &entry.directory,
                &entry.name,
            )),
            Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(&label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(area, 6., accent(ui).gamma_multiply(0.12));
    }
    let left = area.center().x - galley.size().x / 2.;
    ui.painter().galley(
        egui::pos2(left, right.y - galley.size().y / 2.),
        galley,
        accent(ui),
    );
    Pressed {
        left: area.left(),
        clicked: response.clicked(),
    }
}

/// The sidebar's ground.
fn sidebar_fill(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(34, 36, 43)
    } else {
        ui.visuals().panel_fill
    }
}

/// The words of a tinted workspace line, at 4.5:1 or more on its tint in either theme; the
/// mark takes them too where the theme's own colour is too pale (the tour's review, #171).
fn want_words(want: cellix_components::want::Want, tone: Color32, dark: bool) -> Color32 {
    use cellix_components::want::Want;
    match (want, dark) {
        (Want::Approval | Want::Question, false) => Color32::from_rgb(122, 80, 0),
        (Want::Failed, false) => Color32::from_rgb(176, 20, 32),
        (Want::Failed, true) => Color32::from_rgb(236, 160, 168),
        _ => tone,
    }
}

pub(super) fn tile(
    ui: &mut Ui,
    size: egui::Vec2,
    tip: &str,
    selected: bool,
) -> (Rect, egui::Response) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), tip));
    if selected {
        if ui.visuals().dark_mode {
            ui.painter()
                .rect_filled(rect, 6., Color32::from_rgb(57, 51, 70));
            ui.painter().rect_stroke(
                rect,
                6.,
                Stroke::new(1., Color32::from_rgb(73, 64, 88)),
                StrokeKind::Inside,
            );
        } else {
            ui.painter()
                .rect_filled(rect, 7., accent(ui).gamma_multiply(0.16));
        }
    } else if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(rect, 7., ui.visuals().text_color().gamma_multiply(0.08));
    }
    (
        rect,
        response
            .on_hover_text(tip)
            .on_hover_cursor(egui::CursorIcon::PointingHand),
    )
}

pub(super) fn action(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    tip: &str,
    selected: bool,
) -> egui::Response {
    let ink = if selected {
        accent(ui)
    } else {
        ui.visuals().text_color()
    };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(13.), ink);
    let width = if label.is_empty() {
        30.
    } else {
        38. + text.size().x
    };
    let (rect, resp) = tile(ui, vec2(width, TILE_H), tip, selected);
    draw(
        ui,
        rect.left_center() + vec2(15., 0.),
        icon,
        if selected || resp.hovered() {
            ink
        } else {
            ui.visuals().weak_text_color()
        },
    );
    ui.painter().galley(
        rect.left_center() + vec2(29., -text.size().y / 2.),
        text,
        ink,
    );
    resp
}

fn caption(ui: &Ui, rect: Rect, offset: egui::Vec2, text: &str, size: f32, ink: Color32) -> Rect {
    ui.painter().with_clip_rect(rect).text(
        rect.left_center() + offset,
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(size),
        ink,
    )
}

/// The top bar's height, and the height of the action tiles in it: a tile
/// keeps (BAR_H - TILE_H) / 2 = 6 points clear above and below.
const BAR_H: f32 = 36.;
const TILE_H: f32 = 24.;

/// The sidebar's margin.
const SIDEBAR_MARGIN: i8 = 10;

/// What the sidebar's foot row (New machine) stands on: less than its margin,
/// so the row's middle is level with a Cellix client's status row. Cellix's
/// rows take a client's pane down to 4 points over the window's foot
/// (`CLIENT_FOOT` in terminal.rs), and its status row stands in the middle of
/// what's under its sheets, about 20 points over the window's foot at its
/// default row height (measured in the `cellix` scene).
const SIDEBAR_FOOT: i8 = 8;

/// How far over the window's foot the middle of the sidebar's foot row stands.
#[cfg(test)]
const FOOT_MIDDLE: f32 = SIDEBAR_FOOT as f32 + TILE_H / 2.;

// AppKit centers its traffic lights 16 points from the top. Leave the same
// space beyond the last action as around the native controls.
fn title_bar(ui: &Ui, id: &'static str, fill: Color32) -> egui::Panel {
    let mac = ui.ctx().os().is_mac();
    let mut inset = egui::Margin::symmetric(6, 0);
    if mac {
        inset.right = 16;
    }
    egui::Panel::top(id)
        .resizable(false)
        .exact_size(BAR_H)
        .frame(egui::Frame::NONE.fill(fill).inner_margin(inset))
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(12., 18.), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
}

/// A workspace row's line of what it wants (#171): its kind's mark in its colour, then its
/// words, the long ones where they fit whole and else the short ones, which keep the agent's
/// name; the short ones are cut at their end with an ellipsis where even they don't fit.
fn want_line(
    ui: &Ui,
    text: Rect,
    line: &cellix_components::want::Line,
    tone: Color32,
    words_ink: Color32,
) {
    const MARK: f32 = 5.;
    const WORDS: f32 = 34. + 2. * MARK + 5.;
    let middle = text.left_center() + vec2(0., 9.);
    let painter = ui.painter().with_clip_rect(text);
    crate::alerts::shape(
        &painter,
        middle + vec2(34. + MARK, 0.),
        MARK,
        line.want,
        tone,
        ui.visuals().panel_fill,
    );
    let room = (text.width() - WORDS).max(1.);
    let job = |words: &str| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            words.to_owned(),
            FontId::proportional(11.5),
            words_ink,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        painter.layout_job(job)
    };
    // The long words only where they fit whole: cut, they lose what matters, as a finished
    // turn's age. A failure gives up its clauses from the right first, "1 of 14 tests failed"
    // before "Failed" (the tour's review).
    let mut tries = vec![line.long.clone()];
    if line.want == cellix_components::want::Want::Failed {
        let mut words = line.long.as_str();
        while let Some((before, _)) = words.rsplit_once(" · ") {
            tries.push(before.to_owned());
            words = before;
        }
    }
    let galley = (tries.iter().map(|words| job(words)))
        .find(|galley| !galley.elided)
        .unwrap_or_else(|| job(&line.short));
    let top = middle.y - galley.size().y / 2.;
    painter.galley(egui::pos2(text.left() + WORDS, top), galley, words_ink);
}

/// Keep the hostname separator from becoming a fourth dot beside the ellipsis.
fn machine_heading(
    ui: &Ui,
    title: &str,
    color: egui::Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let layout = |label: String| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(label, FontId::proportional(10.5), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let galley = layout(title.to_owned());
    if galley.elided
        && let Some(row) = galley.rows.first()
    {
        let text = row.text();
        if let Some(prefix) = text.strip_suffix('…')
            && prefix.ends_with('.')
        {
            return layout(format!("{}…", prefix.trim_end_matches('.')));
        }
    }
    galley
}

#[test]
fn a_truncated_machine_heading_never_ends_in_four_dots() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let name = "STAGING.EXAMPLE.ORG";
        let mut trimmed = false;
        for width in 55..170 {
            let galley = machine_heading(ui, name, egui::Color32::WHITE, width as f32);
            let text = galley.rows[0].text();
            assert!(!text.ends_with(".…"), "{text}");
            assert!(text == name || text.ends_with('…'), "{text}");
            trimmed |= text == "STAGING.EXAMPLE…";
        }
        assert!(trimmed);
    });
    output.textures_delta.clear();
}

// Center on the window, not the uneven gap between the traffic lights
// and the actions. On smaller screens the title moves clear of the buttons.
fn workspace_title(ui: &Ui, r: Rect, host: &str, name: &str) {
    let bounds = r.shrink2(vec2(8., 0.));
    if bounds.width() < 12. {
        return;
    }
    let muted = ui.visuals().weak_text_color();
    let ink = ui.visuals().text_color();
    let p = ui.painter_at(bounds);
    let label = |text: &str, color, width| {
        let mut job =
            egui::text::LayoutJob::simple_singleline(text.into(), FontId::proportional(13.), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        p.layout_job(job)
    };
    let machine = (bounds.width() >= 150. && host != name)
        .then(|| label(host, muted, (bounds.width() * 0.4).min(180.)));
    let prefix = machine.as_ref().map_or(0., |m| m.size().x + 24.);
    let title = label(name, ink, bounds.width() - prefix);
    let width = prefix + title.size().x;
    let x = (ui.ctx().content_rect().center().x - width / 2.)
        .min(bounds.right() - width)
        .max(bounds.left());
    let y = bounds.center().y;
    if let Some(machine) = machine {
        p.galley(egui::pos2(x, y - machine.size().y / 2.), machine, muted);
        draw(ui, egui::pos2(x + prefix - 12., y), Icon::Next, muted);
    }
    p.galley(egui::pos2(x + prefix, y - title.size().y / 2.), title, ink);
}

const SIDEBAR_BREAKPOINT: f32 = 780.;
fn drawer_id() -> egui::Id {
    egui::Id::unique("workspace-drawer")
}

impl Desktop {
    pub(super) fn toggle_sidebar(&mut self, ctx: &Context) {
        if self.focus && self.page == Page::Session {
            self.focus = false;
        }
        if ctx.content_rect().width() > SIDEBAR_BREAKPOINT {
            self.library.sidebar_hidden = !self.library.sidebar_hidden;
        } else if !self.tabs.is_empty() || !self.library.machines.is_empty() {
            egui::Popup::toggle_id(ctx, drawer_id());
        }
    }

    pub(super) fn focus_exit(&mut self, ui: &mut Ui) {
        title_bar(ui, "focus-navigation", ui.visuals().window_fill).show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                window::background(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    window::controls(ui);
                    if action(
                        ui,
                        Icon::Focus,
                        "Exit focus",
                        "Exit focus · Command/Ctrl + Shift + F",
                        false,
                    )
                    .clicked()
                    {
                        self.focus = false;
                        if let Some(tab) = self.tabs.get_mut(self.current) {
                            tab.active().focus_on_entry(true);
                        }
                    }
                });
            })
        });
    }

    pub(super) fn chrome(&mut self, ui: &mut Ui) {
        let empty = self.tabs.is_empty() && self.library.machines.is_empty();
        let wide = ui.available_width() > SIDEBAR_BREAKPOINT;
        if (wide || empty) && egui::Popup::is_id_open(ui.ctx(), drawer_id()) {
            egui::Popup::close_id(ui.ctx(), drawer_id());
        }
        let sidebar = !empty && wide && !self.library.sidebar_hidden;
        let home = empty && self.page == Page::Home;
        let fill = if home {
            ui.visuals().window_fill()
        } else if ui.visuals().dark_mode {
            Color32::from_rgb(40, 42, 50)
        } else {
            Color32::from_rgb(245, 245, 249)
        };
        title_bar(ui, "navigation", fill)
            .show_separator_line(!home)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                ui.horizontal_centered(|ui| {
                    window::background(ui);
                    if !empty {
                        let toggle = action(
                            ui,
                            Icon::Sidebar,
                            "",
                            if ui.ctx().os().is_mac() {
                                "Toggle sidebar · ⌘ B"
                            } else {
                                "Toggle sidebar · Ctrl Shift B"
                            },
                            false,
                        );
                        if wide {
                            if toggle.clicked() {
                                self.toggle_sidebar(ui.ctx());
                            }
                        } else {
                            let height = ui.ctx().content_rect().height() - 66.;
                            egui::Popup::from_toggle_button_response(&toggle)
                                .id(drawer_id())
                                .layout(egui::Layout::top_down(egui::Align::Min))
                                .width(253.)
                                .show(|ui| {
                                    ui.set_width(233.);
                                    ui.set_height(height);
                                    ui.spacing_mut().item_spacing = vec2(8., 7.);
                                    self.sidebar(ui);
                                });
                        }
                    }
                    if self.page != Page::Session
                        && !home
                        && action(ui, Icon::Back, "", "Back", false).clicked()
                    {
                        self.back();
                    }
                    if !sidebar
                        && !empty
                        && action(ui, Icon::Plus, "", "Add workspace", false).clicked()
                    {
                        self.add_current();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        window::controls(ui);
                        if action(
                            ui,
                            Icon::Settings,
                            "",
                            "Settings",
                            self.page == Page::Settings,
                        )
                        .clicked()
                        {
                            self.toggle_page(Page::Settings);
                        }
                        self.bell(ui, false);
                        if !sidebar {
                            if !empty
                                && action(
                                    ui,
                                    Icon::Compass,
                                    "",
                                    "Global Compass",
                                    self.page == Page::Compass,
                                )
                                .clicked()
                            {
                                self.toggle_page(Page::Compass);
                            }

                            if !empty
                                && action(
                                    ui,
                                    Icon::Gauge,
                                    "",
                                    "Machine",
                                    self.page == Page::Machine,
                                )
                                .clicked()
                            {
                                self.toggle_page(Page::Machine);
                            }

                            if action(
                                ui,
                                Icon::Search,
                                "",
                                "Quick search",
                                self.page == Page::Search,
                            )
                            .clicked()
                            {
                                self.search_workspaces();
                            }
                        }
                        if self.page == Page::Session {
                            divider(ui);
                            self.session_toolbar(ui);
                        }
                    });
                });
            });
        if sidebar {
            let frame = egui::Frame::NONE
                .fill(sidebar_fill(ui))
                .inner_margin(egui::Margin {
                    bottom: SIDEBAR_FOOT,
                    ..egui::Margin::same(SIDEBAR_MARGIN)
                });
            egui::Panel::left("machines")
                .default_size(253.)
                .min_size(210.)
                .max_size((ui.available_width() * 0.32).min(360.))
                .frame(frame)
                .show(ui, |ui| self.sidebar(ui));
        }
    }

    pub(super) fn search_workspaces(&mut self) {
        if self.page == Page::Search && self.machine.is_none() {
            self.back();
            return;
        }
        self.machine = None;
        self.query.clear();
        self.page = Page::Search;
    }

    fn bell(&mut self, ui: &mut Ui, full: bool) {
        let count = self.alert_count();
        let tip = if count == 0 {
            "Notifications".to_string()
        } else {
            format!("Notifications · {count}")
        };
        let response = action(
            ui,
            Icon::Bell,
            if full { &tip } else { "" },
            &tip,
            self.page == Page::Notifications,
        );
        if count > 0 && !full {
            ui.painter()
                .circle_filled(response.rect.right_top() + vec2(-6., 6.), 3., accent(ui));
        }
        if response.clicked() {
            self.toggle_page(Page::Notifications);
        }
    }

    fn session_toolbar(&mut self, ui: &mut Ui) {
        if action(ui, Icon::Close, "", "Close workspace", false).clicked() {
            self.ask_close(closing::Scope::Workspace);
        }
        if action(
            ui,
            Icon::Focus,
            "",
            "Focus · return with Command/Ctrl + Shift + F",
            false,
        )
        .clicked()
        {
            self.focus = true;
        }
        self.split_button(ui);
        let tab = &mut self.tabs[self.current];
        divider(ui);
        if !standalone(&tab.entry) {
            let (icon, label) = if tab.in_shell {
                (Icon::Code, "Cellix")
            } else {
                (Icon::Terminal, "Terminal")
            };
            if action(
                ui,
                icon,
                if ui.available_width() > 255. {
                    label
                } else {
                    ""
                },
                label,
                false,
            )
            .clicked()
            {
                tab.toggle_shell();
            }
        }
        let state = tab.active().label();
        if action(
            ui,
            Icon::Info,
            "",
            &format!("{state} · Connection details"),
            false,
        )
        .clicked()
        {
            self.page = Page::Diagnostics;
        }
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
        let host = self.library.machine_label(&tab.entry);
        resp.on_hover_text(format!(
            "{host} / {}\n{}",
            tab.entry.name, tab.entry.directory
        ));
        workspace_title(ui, r, host, &tab.entry.name);
    }

    fn machine_editor(&self, machine: &Bookmark) -> Option<usize> {
        let key = machine.machine_key();
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                !t.disconnected
                    && !matches!(t.entry.kind, Kind::Shell | Kind::Custom)
                    && t.entry.machine_key() == key
                    && t.client.live()
            })
            .min_by_key(|(i, _)| *i != self.current)
            .map(|(i, _)| i)
    }

    fn machine_settings(&mut self, machine: &Bookmark, ctx: &Context) {
        if self.page == Page::Edit && self.draft.machine_key() == machine.machine_key() {
            self.back();
            return;
        }
        self.focus = false;
        self.error.clear();
        if let Some(i) = self.machine_editor(machine) {
            let tab = &mut self.tabs[i];
            tab.shell_focus = false;
            if let Some(shell) = &mut tab.shell {
                shell.focus_on_entry(false);
            }
            self.select(i);
            self.tabs[i].client.open_settings();
            return;
        }
        if let Some(i) = self.library.machine_index(machine) {
            self.edit_machine(Some(i));
            return;
        }
        // A saved connection is still editable while its editor is unreachable.
        // Never send the shortcut to an SSH login prompt or a standalone shell.
        let key = machine.machine_key();
        let current = self.tabs.get(self.current).map(|t| &t.entry);
        let saved = self
            .library
            .bookmarks
            .iter()
            .enumerate()
            .filter(|(_, b)| b.machine_key() == key)
            .min_by_key(|(_, b)| !current.is_some_and(|entry| entry.same_target(b)));
        if let Some((i, b)) = saved {
            self.edit(b.kind, Some(i));
        } else if matches!(machine.kind, Kind::Local | Kind::Shell) {
            self.browse_machine(machine.clone(), ctx);
        } else {
            self.edit(machine.kind, None);
            self.draft = machine.clone();
        }
    }

    /// The sidebar's rows by machine: the open workspaces, then saved and
    /// running ones not open, each once.
    pub(super) fn sidebar_groups(&self) -> SidebarGroups {
        let mut groups = std::collections::BTreeMap::new();
        for (i, t) in self.tabs.iter().enumerate() {
            groups
                .entry(t.entry.machine_key())
                .or_insert_with(Vec::new)
                .push((t.entry.clone(), Some(i)));
        }
        let running = self.running_entries();
        for b in self.library.bookmarks.iter().chain(&running) {
            if !groups
                .get(&b.machine_key())
                .is_some_and(|group| group.iter().any(|(entry, _)| entry.same_target(b)))
            {
                groups
                    .entry(b.machine_key())
                    .or_default()
                    .push((b.clone(), None));
            }
        }
        groups.entry((0, "Local".into())).or_default();
        for machine in &self.library.machines {
            groups
                .entry(machine.entry(&self.space).machine_key())
                .or_default();
        }
        groups
    }

    /// Says at the sidebar's foot that memory is short where a workspace runs, the one in
    /// front before the others. Its server reads its own machine. For one on the machine
    /// Desktop runs on, a press opens the Machine page; another has no page here yet, so the
    /// press goes to its workspace.
    fn memory_sign(&mut self, ui: &mut Ui) {
        let front = self.tabs.get(self.current).map(|_| self.current);
        let short = (front.into_iter())
            .chain(0..self.tabs.len())
            .find_map(|at| Some((at, self.tabs[at].client.memory_short()?.free)));
        let Some((at, free)) = short else {
            return;
        };
        let entry = &self.tabs[at].entry;
        let here = entry.kind == Kind::Local;
        let free = free.map(|bytes| format!("{:.1} GB free", bytes as f64 / f64::from(1 << 30)));
        let (words, tip) = if here {
            let free = free.map_or_else(String::new, |free| format!(" · {free}"));
            (
                format!("Memory short{free}"),
                "See what holds it".to_string(),
            )
        } else {
            let tip = free.map_or_else(String::new, |free| format!("{free}. "));
            (
                format!("Memory short · {} · {}", entry.destination(), entry.name),
                format!("{tip}Go to {}", entry.name),
            )
        };
        // The page, or that workspace: a press let go on a sign that has changed does nothing.
        let target = (!here).then(|| {
            (
                entry.machine_key(),
                entry.directory.clone(),
                entry.name.clone(),
            )
        });
        // A chip on its own wash, with the page's mark, as the board has it.
        let sign = ui.push_id(("memory-sign", target), |ui| {
            let size = vec2(ui.available_width(), TILE_H);
            let (rect, response) = tile(ui, size, &tip, false);
            let amber = crate::alerts::approval_colour(ui);
            let wash = if response.hovered() { 0.28 } else { 0.18 };
            ui.painter()
                .rect_filled(rect, 6., amber.gamma_multiply(wash));
            draw(ui, rect.left_center() + vec2(15., 0.), Icon::Gauge, amber);
            let mut job =
                egui::text::LayoutJob::simple_singleline(words, FontId::proportional(13.), amber);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 36.);
            let galley = ui.painter().layout_job(job);
            let at = egui::pos2(rect.left() + 28., rect.center().y - galley.size().y / 2.);
            ui.painter().galley(at, galley, amber);
            response
        });
        if sign.inner.clicked() {
            if here {
                self.page = Page::Machine;
            } else {
                self.select(at);
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        let muted = ui.visuals().weak_text_color();
        let width = ui.available_width();
        let (r, response) = tile(
            ui,
            vec2(width, 34.),
            "Quick search",
            self.page == Page::Search,
        );
        if ui.visuals().dark_mode && !response.hovered() && self.page != Page::Search {
            ui.painter()
                .rect_filled(r, 7., Color32::from_rgb(48, 51, 60));
        }
        ui.painter().rect_stroke(
            r,
            7.,
            ui.visuals().widgets.noninteractive.bg_stroke,
            StrokeKind::Inside,
        );
        draw(ui, r.left_center() + vec2(16., 0.), Icon::Search, muted);
        caption(ui, r, vec2(32., 0.), "Quick search", 13., muted);
        let mac = ui.ctx().os().is_mac();
        let claimed = self.page == Page::Session
            && self
                .tabs
                .get_mut(self.current)
                .is_some_and(|t| t.active().claims_search_key(mac));
        if !claimed {
            ui.painter().text(
                r.right_center() - vec2(10., 0.),
                Align2::RIGHT_CENTER,
                if mac { "⌘ K" } else { "Ctrl Shift K" },
                FontId::proportional(11.),
                muted,
            );
        }
        if response.clicked() {
            self.search_workspaces();
        }
        if action(
            ui,
            Icon::Compass,
            "Global Compass",
            "Global Compass",
            self.page == Page::Compass,
        )
        .clicked()
        {
            self.toggle_page(Page::Compass);
        }
        if action(
            ui,
            Icon::Gauge,
            "Machine",
            "Machine",
            self.page == Page::Machine,
        )
        .clicked()
        {
            self.toggle_page(Page::Machine);
        }
        ui.separator();
        let groups = self.sidebar_groups();
        egui::ScrollArea::vertical()
            .max_height((ui.available_height() - 56.).max(60.))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for ((kind, host), entries) in groups {
                    ui.add_space(7.);
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 26.), Sense::hover());
                    let local = kind == Kind::Local as u8;
                    let fallback = Bookmark {
                        space: self.space.clone(),
                        ..Default::default()
                    };
                    let saved = self
                        .library
                        .machines
                        .iter()
                        .find(|m| m.kind as u8 == kind && m.host == host)
                        .map(|m| m.entry(&self.space));
                    let machine = saved
                        .as_ref()
                        .or_else(|| entries.first().map(|(b, _)| b))
                        .unwrap_or(&fallback);
                    let host = self.library.machine_label(machine).to_owned();
                    let heading = if local { muted } else { accent(ui) };
                    draw(
                        ui,
                        r.left_center() + vec2(14., 0.),
                        if local { Icon::Laptop } else { Icon::Server },
                        heading,
                    );
                    let title = if local && cfg!(target_os = "macos") {
                        "THIS MAC".to_owned()
                    } else if local {
                        "LOCAL".to_owned()
                    } else {
                        host.to_uppercase()
                    };
                    let mut header = r;
                    if machine.kind != Kind::Custom {
                        header.max.x -= 30.;
                        let add = Rect::from_min_max(egui::pos2(header.max.x, r.top()), r.max);
                        let response = ui
                            .interact(
                                add,
                                ui.scope_id().with(("add-folder", machine.machine_key())),
                                Sense::click(),
                            )
                            .on_hover_text(format!("Add workspace on {host}"));
                        if response.hovered() {
                            ui.painter()
                                .rect_filled(add, 6., accent(ui).gamma_multiply(0.12));
                        }
                        draw(ui, add.center(), Icon::Plus, heading);
                        if response.clicked() {
                            self.add_workspace(
                                saved
                                    .clone()
                                    .or_else(|| entries.first().map(|(b, _)| b.clone())),
                            );
                        }
                    }
                    let right = header.max;
                    header.max.x -= 30.;
                    let settings = Rect::from_min_max(egui::pos2(header.max.x, r.top()), right);
                    let tip = if self.machine_editor(machine).is_some() {
                        format!("Cellix settings on {host}")
                    } else if local
                        && !self
                            .library
                            .bookmarks
                            .iter()
                            .any(|b| b.machine_key() == machine.machine_key())
                    {
                        "Open a local workspace to access Cellix settings".to_owned()
                    } else {
                        format!("Edit connection settings for {host}")
                    };
                    let gear = ui
                        .interact(
                            settings,
                            ui.scope_id()
                                .with(("machine-settings", machine.machine_key())),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    gear.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &tip)
                    });
                    let gear = gear.on_hover_text(tip);
                    if gear.hovered() || gear.has_focus() {
                        ui.painter()
                            .rect_filled(settings, 6., accent(ui).gamma_multiply(0.12));
                    }
                    draw(ui, settings.center(), Icon::Settings, heading);
                    if gear.clicked() {
                        self.machine_settings(machine, ui.ctx());
                    }
                    let right = header.max;
                    header.max.x -= 30.;
                    let button = Rect::from_min_max(egui::pos2(header.max.x, r.top()), right);
                    let tip = format!("Open terminal on {host}");
                    let response = ui
                        .interact(
                            button,
                            ui.scope_id()
                                .with(("machine-terminal", machine.machine_key())),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(&tip);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &tip)
                    });
                    if response.hovered() || response.has_focus() {
                        ui.painter()
                            .rect_filled(button, 6., accent(ui).gamma_multiply(0.12));
                    }
                    draw(ui, button.center(), Icon::Terminal, heading);
                    if response.clicked() {
                        egui::Popup::close_id(ui.ctx(), drawer_id());
                        self.open_terminal(machine.clone());
                        return;
                    }
                    if let Some(first) = entries.iter().find_map(|(_, index)| *index) {
                        let right = header.max;
                        header.max.x -= 28.;
                        let close = Rect::from_min_max(egui::pos2(header.max.x, r.top()), right);
                        let response = ui
                            .interact(
                                close,
                                ui.scope_id().with(("close-machine", machine.machine_key())),
                                Sense::click(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(format!("Close workspaces on {host}"));
                        if response.hovered() {
                            ui.painter()
                                .rect_filled(close, 6., accent(ui).gamma_multiply(0.12));
                        }
                        draw(ui, close.center(), Icon::Close, heading);
                        if response.clicked() {
                            if self.tabs[self.current].entry.machine_key() != machine.machine_key()
                            {
                                self.select(first);
                            }
                            self.ask_close(closing::Scope::Machine);
                        }
                    }
                    let open = ui
                        .interact(
                            header,
                            ui.scope_id().with(("machine", machine.machine_key())),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!("All workspaces on {host}"));
                    if open.hovered()
                        || (self.page == Page::Search
                            && self
                                .machine
                                .as_ref()
                                .is_some_and(|b| b.machine_key() == machine.machine_key()))
                    {
                        ui.painter()
                            .rect_filled(header, 6., accent(ui).gamma_multiply(0.10));
                    }
                    if open.clicked() {
                        if self.page == Page::Search
                            && self
                                .machine
                                .as_ref()
                                .is_some_and(|b| b.machine_key() == machine.machine_key())
                        {
                            self.back();
                        } else {
                            self.browse_machine(machine.clone(), ui.ctx());
                        }
                    }
                    let title = if local && header.width() < 90. {
                        "LOCAL"
                    } else {
                        &title
                    };
                    let galley =
                        machine_heading(ui, title, heading, (header.width() - 32.).max(1.));
                    ui.painter().galley(
                        header.left_center() + vec2(30., -galley.size().y / 2.),
                        galley,
                        heading,
                    );
                    let machine = machine.clone();
                    for (b, index) in entries {
                        let active = index == Some(self.current) && self.page == Page::Session;
                        let shell = index.is_some_and(|i| self.tabs[i].in_shell) || standalone(&b);
                        let picker = index.is_some_and(|i| self.tabs[i].client.picker());
                        let amber = Color32::from_rgb(223, 183, 120);
                        let green = Color32::from_rgb(140, 196, 164);
                        // A spinner while its connection, or its machine's, is
                        // being made; Retry where it couldn't be.
                        let mut busy = false;
                        let mut retry = None;
                        let mut reason = None;
                        let (status, color) = if let Some(i) = index {
                            let terminal = self.tabs[i].active();
                            let state = terminal.connection_state();
                            let status = terminal.status();
                            busy = state.progress().is_some();
                            if let Some(why) = state.couldnt_connect() {
                                reason = Some(why.to_owned());
                                retry = Some(RowRetry::Workspace(i));
                            }
                            let color = if terminal.live() || status == "Connected" {
                                green
                            } else {
                                amber
                            };
                            (status, color)
                        } else if let remote_sessions::Reach::Checking = self.remote.reach(&b) {
                            busy = true;
                            ("Connecting…".to_owned(), amber)
                        } else if let remote_sessions::Reach::Failed(why) = self.remote.reach(&b) {
                            reason = Some(why.to_owned());
                            retry = Some(RowRetry::Machine(machine.clone()));
                            ("Couldn't connect".to_owned(), amber)
                        } else if self.running.find(&b).is_some()
                            || self.remote.identity(&b).is_some()
                        {
                            ("Running in Cellix".into(), green)
                        } else {
                            (
                                "Saved workspace".to_owned(),
                                Color32::from_rgb(133, 139, 152),
                            )
                        };
                        // What the workspace wants, from its Notifications and in the words
                        // every surface says it in (#171): said while it's reached, as
                        // connection trouble and its Retry are said first.
                        let wants = (retry.is_none() && !busy)
                            .then(|| self.alerts.line(&b))
                            .flatten();
                        let status = wants.as_ref().map_or(status, |w| w.long.clone());
                        let width = ui.available_width();
                        let tip = match &reason {
                            Some(why) => format!("{status} · {why}"),
                            None => status.clone(),
                        };
                        let (r, response) = tile(
                            ui,
                            vec2(width, 51.),
                            &format!("{} · {host}\n{}\n{tip}", b.name, b.directory),
                            active,
                        );
                        let ink = if active && ui.visuals().dark_mode {
                            Color32::from_rgb(240, 233, 255)
                        } else {
                            ui.visuals().text_color()
                        };
                        let dark = ui.visuals().dark_mode;
                        let theme = cellix_components::theme::Theme::named(Some(if dark {
                            "dark"
                        } else {
                            "light"
                        }));
                        let want_ink = wants.as_ref().map(|w| {
                            let cellix_render::Rgb(r, g, b) = w.want.colour(&theme);
                            Color32::from_rgb(r, g, b)
                        });
                        // Tinted over the whole row while it waits on the person or failed;
                        // a selected row keeps its edge (the person's pick, A). The tint
                        // stands in the selection's fill, on the sidebar's ground: over the
                        // lavender, amber read as brown.
                        if let (Some(w), Some(tone)) = (&wants, want_ink)
                            && w.tint
                        {
                            let painter = ui.painter();
                            painter.rect_filled(r, 7., sidebar_fill(ui));
                            painter.rect_filled(
                                r,
                                6.,
                                tone.gamma_multiply(if dark { 0.2 } else { 0.18 }),
                            );
                            if active {
                                painter.rect_stroke(
                                    r,
                                    6.,
                                    Stroke::new(1., accent(ui).gamma_multiply(0.8)),
                                    StrokeKind::Inside,
                                );
                            }
                        }
                        draw(
                            ui,
                            r.left_center() + vec2(17., 0.),
                            if picker {
                                Icon::Folder
                            } else if shell {
                                Icon::Terminal
                            } else {
                                Icon::Code
                            },
                            if active { accent(ui) } else { muted },
                        );
                        let mut text = r;
                        let removable = index.is_none()
                            && self
                                .library
                                .bookmarks
                                .iter()
                                .any(|saved| saved.same_target(&b));
                        text.max.x -= if removable { 51. } else { 23. };
                        let status_x = if removable { 41. } else { 13. };
                        let mut retried = false;
                        // Amber is for what went wrong: the words under the
                        // name say so; the spinner stays quiet.
                        let warn = if ui.visuals().dark_mode {
                            amber
                        } else {
                            Color32::from_rgb(168, 107, 0)
                        };
                        if let Some(target) = &retry {
                            // Where a row's trash or dot ends, on every row.
                            let words =
                                retry_button(ui, r.right_center() - vec2(9.5, 0.), (&b, &host));
                            text.max.x = text.max.x.min(words.left - 8.);
                            if words.clicked {
                                retried = true;
                                match target {
                                    RowRetry::Workspace(i) => {
                                        let tab = &mut self.tabs[*i];
                                        tab.active().retry();
                                        tab.disconnected = false;
                                    }
                                    RowRetry::Machine(machine) => {
                                        self.refresh_machine(machine, ui.ctx());
                                    }
                                }
                            }
                        } else if busy {
                            spinner(ui, r.right_center() - vec2(status_x, 0.), 4.5, muted);
                        } else if color == green {
                            // The light theme's own green: the dark one vanished on a tint.
                            let dot = if dark {
                                color
                            } else {
                                Color32::from_rgb(26, 127, 55)
                            };
                            ui.painter().circle_filled(
                                r.right_center() - vec2(status_x, 0.),
                                3.5,
                                dot,
                            );
                        } else {
                            // Not connected is a hollow ring, the dot's size and quieter than
                            // the trash beside it: amber is for what needs the person, and a
                            // row that can't be reached says so in words (#171).
                            // Stronger on a tint, where the quiet grey fell under 3:1.
                            let tinted = wants.as_ref().is_some_and(|w| w.tint);
                            let ring = match (dark, tinted) {
                                (true, false) => Color32::from_rgb(110, 115, 128),
                                (false, false) => Color32::from_rgb(128, 134, 150),
                                (true, true) => Color32::from_rgb(140, 146, 160),
                                (false, true) => Color32::from_rgb(110, 116, 132),
                            };
                            ui.painter().circle_stroke(
                                r.right_center() - vec2(status_x, 0.),
                                3.,
                                Stroke::new(1., ring),
                            );
                        }
                        caption(ui, text, vec2(34., -9.), &b.name, 13.5, ink);
                        if let (Some(w), Some(tone)) = (&wants, want_ink) {
                            let words = want_words(w.want, tone, dark);
                            let (mark, words) = if w.tint {
                                (words, words)
                            } else {
                                (tone, muted)
                            };
                            want_line(ui, text, w, mark, words);
                        } else {
                            caption(
                                ui,
                                text,
                                vec2(34., 9.),
                                &status,
                                11.5,
                                if retry.is_some() { warn } else { muted },
                            );
                        }
                        // While it can't be reached, Retry stands where the
                        // trash does; the trash is back once it settles.
                        if removable
                            && retry.is_none()
                            && remove_button(ui, r.right_center() - vec2(16., 0.), &b)
                        {
                            egui::Popup::close_id(ui.ctx(), drawer_id());
                            self.removing = Some(b);
                        } else if response.clicked() && !retried {
                            if let Some(i) = index {
                                self.select(i);
                            } else {
                                self.open(b, None);
                            }
                        }
                        // An open workspace's server can be started again from its row,
                        // as when it's hung and its own palette can't answer (#116).
                        if let Some(i) = index
                            && !shell
                            && self.can_restart_server(i)
                        {
                            let mut restart = false;
                            let menu = |ui: &mut Ui| {
                                if ui.button("Restart Workspace Server").clicked() {
                                    restart = true;
                                    ui.close();
                                }
                            };
                            if self.open_row_menu {
                                // A scene's: the same menu, in egui's menu frame and style,
                                // where a right press on the row's name opens it. A popup's
                                // first frame only sizes it, and a scene's picture is of its
                                // first frame.
                                egui::Area::new(egui::Popup::default_response_id(&response))
                                    .order(egui::Order::Foreground)
                                    .fixed_pos(response.rect.left_center() + vec2(34., 4.))
                                    .fade_in(false)
                                    .show(ui.ctx(), |ui| {
                                        egui::containers::menu::menu_style(ui.style_mut());
                                        egui::Frame::menu(ui.style()).show(ui, menu);
                                    });
                            } else {
                                response.context_menu(menu);
                            }
                            if restart {
                                self.restart_workspace_server(i, None);
                            }
                        }
                    }
                }
            });
        // The foot stands on SIDEBAR_FOOT, level with a Cellix client's status
        // row, whatever the list holds.
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if action(ui, Icon::Plus, "New machine", "Connect a machine", false).clicked() {
                if self.page == Page::Edit && matches!(self.machine_form, Some(machines::Form::New))
                {
                    self.back();
                } else {
                    self.edit_machine(None);
                }
            }
            self.memory_sign(ui);
            ui.separator();
        });
    }
}

#[cfg(all(test, unix))]
#[test]
fn narrow_drawer_shortcut_and_focus_exit() {
    use egui::{Event, RawInput, pos2};
    let ctx = Context::default();
    let dir = tempfile::tempdir().unwrap();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            kind: Kind::Shell,
            space: app.space.clone(),
            name: "Terminal".into(),
            directory: dir.path().display().to_string(),
            host: String::new(),
            keepalive: None,
        },
        None,
    );
    let frame = |app: &mut Desktop, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(680., 440.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(!frame(&mut app, vec![]).contains("Quick search"));
    let modifiers = if ctx.os().is_mac() {
        Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::SHIFT
    };
    let toggle = || {
        vec![
            Event::ModifiersChanged(modifiers),
            Event::Key {
                key: Key::B,
                modifiers,
                physical_key: None,
                pressed: true,
                repeat: false,
            },
        ]
    };
    frame(&mut app, toggle());
    assert!(frame(&mut app, vec![]).contains("Quick search"));
    frame(&mut app, toggle());
    assert!(!frame(&mut app, vec![]).contains("Quick search"));
    app.focus = true;
    let pos = pos2(if ctx.os().is_mac() { 630. } else { 505. }, 18.);
    frame(&mut app, vec![Event::PointerMoved(pos)]);
    assert!(frame(&mut app, vec![]).contains("Exit focus"));
    for pressed in [true, false] {
        frame(
            &mut app,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    assert!(!app.focus);
}

#[test]
fn offline_machine_settings_edit_only_the_selected_connection() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    let guest = Bookmark {
        name: "Remote".into(),
        space: app.space.clone(),
        kind: Kind::Ssh,
        host: "lab".into(),
        directory: "~/work".into(),
        ..Default::default()
    };
    app.library.bookmarks.push(Bookmark {
        kind: Kind::Vitrine,
        ..guest.clone()
    });
    app.library.bookmarks.push(guest.clone());
    app.machine_settings(&guest, &ctx);
    assert!(app.page == Page::Edit && app.tabs.is_empty());
    assert_eq!(app.editing, Some(1));
    assert_eq!(app.draft, guest);
}

#[cfg(unix)]
#[test]
fn machine_settings_target_the_active_live_editor_not_its_shell() {
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    bootstrap::tests::executable(
        dir.path(),
        "editor",
        r#"
stty raw -echo
printf '\033]777;cellix;1;ready;0123456789abcdef0123456789abcdef\033\\'
printf '\033]777;cellix;1;inbox;[]\033\\'
exec cat > "$3/input"
"#,
    );
    for name in ["first", "second"] {
        let directory = dir.path().join(name);
        std::fs::create_dir(&directory).unwrap();
        let client = Terminal::new(
            Profile::Local {
                executable: dir.path().join("editor"),
                directory: directory.clone(),
                theme: "auto".into(),
            },
            None,
        );
        app.tabs.push(Tab {
            entry: Bookmark {
                name: name.into(),
                space: app.space.clone(),
                directory: directory.display().to_string(),
                ..Default::default()
            },
            client,
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    // Waited for as Desktop waits for a workspace it opens: until each says it's live or that
    // it couldn't connect, up to Desktop's own minute. Beside every other test it took past
    // the 5 s it once had, where alone it takes a third of a second.
    let deadline = Instant::now() + Duration::from_secs(60);
    while !app.tabs.iter().all(|tab| tab.client.live()) {
        for tab in &mut app.tabs {
            tab.client.tick(&ctx);
            let state = tab.client.connection_state();
            assert!(
                state.couldnt_connect().is_none(),
                "{} couldn't connect: {state:?} {}",
                tab.entry.name,
                tab.client.diagnostics()
            );
        }
        assert!(Instant::now() < deadline, "editor handshake timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    let machine = app.tabs[0].entry.clone();
    app.current = 1;
    app.tabs[1].in_shell = true;
    app.tabs[1].shell_focus = true;
    app.tabs[1].shell = Some(Terminal::new(
        Profile::Shell {
            executable: "/bin/cat".into(),
            directory: dir.path().to_owned(),
        },
        None,
    ));
    app.machine_settings(&machine, &ctx);
    assert!(app.page == Page::Session && app.current == 1);
    assert!(!app.tabs[1].shell_focus);
    let received = |name: &str| {
        std::fs::read(dir.path().join(name).join("input"))
            .unwrap_or_default()
            .ends_with(b"\x1b[44;5u")
    };
    while !received("second") {
        assert!(Instant::now() < deadline, "missing settings shortcut");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!received("first"));
    app.tabs[1].client.disconnect();
    app.machine_settings(&machine, &ctx);
    assert_eq!(app.current, 0);
}

#[test]
fn the_sidebar_foot_stands_level_with_a_client_status_row() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            space: app.space.clone(),
            name: "Orchard".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        },
        None,
    );
    for height in [480., 733., 1000.] {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., height))),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| app.chrome(ui));
        frame.textures_delta.clear();
        let foot = frame
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "New machine" => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("the sidebar's foot");
        // Level with a Cellix client's status row, which stands as low
        // whatever the window's height.
        assert!(
            (height - foot.center().y - FOOT_MIDDLE).abs() <= 1.,
            "{height}: {foot:?}"
        );
    }
}

#[test]
fn mac_window_title_and_actions_share_the_native_controls_axis() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    ctx.set_os(egui::os::OperatingSystem::Mac);
    let mut app = Desktop::load(dir.path().join("profiles.json"), &ctx).unwrap();
    app.open(
        Bookmark {
            space: app.space.clone(),
            name: "Orchard".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        },
        None,
    );
    for width in [1280., 680.] {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 480.))),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| app.chrome(ui));
        frame.textures_delta.clear();
        let text = |name| {
            frame.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.pos.y < BAR_H && t.galley.text() == name => {
                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                }
                _ => None,
            })
        };
        let title = text("Orchard").expect("visible workspace title");
        // The bar's own centre; AppKit's lights sit 16 points down, 2 above it.
        assert!((title.center().y - BAR_H / 2.).abs() <= 1.);
        if width > 1000. {
            let group = title.union(text("Local").unwrap());
            assert!((group.center().x - width / 2.).abs() <= 1.);
        } else {
            assert!(title.left() >= 150. && title.right() <= width - 260.);
        }
        let gear = frame.shapes.iter().find_map(|s| match &s.shape {
            egui::Shape::Circle(c) if c.radius == 5.6 && c.center.y < BAR_H => Some(c.center),
            _ => None,
        });
        assert_eq!(gear, Some(egui::pos2(width - 31., 17.5)));
    }
}

#[test]
fn a_selected_top_bar_button_and_its_badge_sit_inside_the_bar_with_space_around() {
    for mac in [true, false] {
        let ctx = Context::default();
        ctx.set_os(if mac {
            egui::os::OperatingSystem::Mac
        } else {
            egui::os::OperatingSystem::Windows
        });
        let mut found = None;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 400.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let bar = title_bar(ui, "t", Color32::WHITE).show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    let r = action(ui, Icon::Bell, "", "Notifications", true);
                    found = Some(r.rect);
                });
            });
            let tile = found.unwrap();
            let bar = bar.response.rect;
            assert!(tile.top() - bar.top() >= 5., "{tile:?} in {bar:?}");
            assert!(bar.bottom() - tile.bottom() >= 5., "{tile:?} in {bar:?}");
            assert!((tile.top() - bar.top() - (bar.bottom() - tile.bottom())).abs() <= 1.);
            // The unread dot is drawn at the tile's top right, 6 points in, radius 3.
            let dot = tile.right_top() + vec2(-6., 6.);
            assert!(dot.y - 3. >= bar.top() && dot.y + 3. <= bar.bottom());
        });
        out.textures_delta.clear();
        assert!(found.is_some());
    }
}
