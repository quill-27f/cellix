use super::controls::*;
use super::{Page, State, mac};
use cellix_wire::WireCommand;
use egui::{Align2, FontId, Key, Rect, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, pos2, vec2};
use serde::Deserialize;

#[derive(Default, Deserialize)]
pub(super) struct Diagnostics {
    lines: Vec<Log>,
    network: Vec<String>,
}

#[derive(Deserialize)]
struct Log {
    level: String,
    text: String,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Tab {
    #[default]
    Console,
    Network,
    Elements,
}

pub(super) fn output(json: &str, network: bool) -> Result<String, String> {
    let report: Diagnostics =
        serde_json::from_str(json).map_err(|_| "Could not read diagnostics")?;
    Ok(if network {
        report.network.join("\n")
    } else {
        report
            .lines
            .iter()
            .map(|line| format!("{}  {}", line.level, line.text))
            .collect::<Vec<_>>()
            .join("\n")
    })
}

impl Page {
    pub(super) fn dismiss_comment(&mut self) {
        self.comment.clear();
        self.preview = None;
        self.composing = false;
        self.focus_comment = false;
        self.more = false;
    }

    pub(super) fn dock(&mut self, ui: &mut Ui, area: Rect, state: &State, web: &mac::Web) {
        let bar = row(area, area.top());
        let mut x = 3.;
        for (tab, name, w) in [
            (Tab::Console, "Console", 84.),
            (Tab::Network, "Network", 85.),
            (Tab::Elements, "Elements", 90.),
        ] {
            let item = strip(bar, x, w);
            let active = self.tab == tab;
            if press(ui, item, name, false) {
                self.tab = tab;
            }
            ui.painter().text(
                item.center(),
                Align2::CENTER_CENTER,
                name,
                FontId::proportional(13.),
                if active { text(ui) } else { dim(ui) },
            );
            if active {
                rule(ui, item, accent(ui));
            }
            x += w;
        }
        let mut body = area.shrink2(vec2(12., 6.));
        body.min.y += ROW;
        if !body.is_positive() {
            return;
        }
        let mut dock = ui.new_child(UiBuilder::new().id_salt("browser-tools").max_rect(body));
        dock.set_clip_rect(body.intersect(ui.clip_rect()));
        dock.spacing_mut().item_spacing = vec2(6., 6.);
        if self.tab == Tab::Elements {
            let button = if state.picking {
                "Cancel pick"
            } else if self.picked.is_some() {
                "Inspect another element"
            } else {
                "Inspect element"
            };
            if dock
                .add_enabled(!state.busy, egui::Button::new(button))
                .clicked()
            {
                self.dismiss_comment();
                web.act(if state.picking { "cancel" } else { "pick" }, "");
            }
            if let Some(el) = &self.picked {
                dock.add(
                    egui::Label::new(egui::RichText::new(&el.selector).monospace()).truncate(),
                )
                .on_hover_text(&el.selector);
                dock.add(egui::Label::new(format!("{}  ·  {}", el.size, el.font)).truncate())
                    .on_hover_text(&el.font);
                dock.add(egui::Label::new(format!("{} on {}", el.color, el.background)).truncate());
            } else {
                dock.label("Pick an element to see its size, font and colours.");
            }
            return;
        }
        let data = serde_json::from_str::<Diagnostics>(&state.diagnostics).unwrap_or_default();
        let mono = FontId::monospace(12.);
        egui::ScrollArea::both()
            .id_salt(("web-log", self.tab as u8))
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show(&mut dock, |ui| {
                if self.tab == Tab::Console {
                    if data.lines.is_empty() {
                        ui.weak("No console messages yet");
                    }
                    for log in &data.lines {
                        let (mark, ink) = match log.level.as_str() {
                            "error" => ("!", colour(ui, 0xdc8c95, 0xc20e35)),
                            "warn" => ("!", gold(ui)),
                            _ => ("›", dim(ui)),
                        };
                        ui.label(
                            egui::RichText::new(format!(" {mark}   {}", log.text))
                                .font(mono.clone())
                                .color(ink),
                        );
                    }
                } else {
                    if data.network.is_empty() {
                        ui.weak("No page requests yet");
                    }
                    for request in &data.network {
                        ui.label(
                            egui::RichText::new(request)
                                .font(mono.clone())
                                .color(dim(ui)),
                        );
                    }
                }
            });
    }

    /// The native view sits above egui. Freeze a private preview while the
    /// person writes so the pin and card share the selected element's frame.
    pub(super) fn card(&mut self, ui: &mut Ui, page: Rect, out: &mut Vec<WireCommand>) {
        let Some(el) = &self.picked else { return };
        let selected = Rect::from_min_size(
            page.min + vec2(el.x * page.width(), el.y * page.height()),
            vec2(el.w * page.width(), el.h * page.height()),
        )
        .intersect(page);
        let width = (page.width() - 46.).clamp(170., 300.);
        let height = 134.;
        let left = page.right() - width - 10.;
        // In a narrow table, leave the following row legible too when
        // there is room. Otherwise stay close to the selected edge.
        let ideal = if page.width() < 610. && selected.bottom() + height + 16. <= page.bottom() {
            let below = selected.bottom() + 8.;
            if below + selected.height() + height + 8. <= page.bottom() {
                below + selected.height()
            } else {
                below
            }
        } else if page.width() < 610. && selected.top() - height - 18. >= page.top() {
            selected.top() - height - 10.
        } else {
            selected.center().y - 54.
        };
        let top = ideal.clamp(
            page.top() + 8.,
            (page.bottom() - height - 8.).max(page.top() + 8.),
        );
        let card = Rect::from_min_size(pos2(left, top), vec2(width, height));
        let pin_x = if card.top() > selected.bottom() || card.bottom() < selected.top() {
            left + 14.
        } else {
            left - 20.
        };
        let pin = pos2(
            pin_x.min(selected.right() - 5.).max(page.left() + 14.),
            selected
                .center()
                .y
                .clamp(page.top() + 14., page.bottom() - 14.),
        );
        let p = ui.painter().with_clip_rect(page);
        if selected.is_positive() {
            p.rect_stroke(
                selected.expand(0.5),
                1.,
                Stroke::new(1.5, gold(ui)),
                StrokeKind::Middle,
            );
        }
        p.circle_filled(pin, 11., gold(ui));
        p.text(
            pin,
            Align2::CENTER_CENTER,
            "1",
            FontId::proportional(13.),
            colour(ui, 0x17191d, 0xffffff),
        );
        let raised = colour(ui, 0x25272b, 0xffffff);
        p.add(
            egui::epaint::Shadow {
                offset: [0, 1],
                blur: 10,
                spread: 0,
                color: egui::Color32::from_black_alpha(70),
            }
            .as_shape(card, 9.),
        );
        p.rect(
            card,
            9.,
            raised,
            Stroke::new(1., line(ui)),
            StrokeKind::Inside,
        );
        let inner = card.shrink2(vec2(15., 10.));
        let mut head = row(inner, inner.top());
        let mark = head.left_center() + vec2(6., -1.);
        let pen = Stroke::new(1.25, gold(ui));
        p.circle_stroke(mark, 4.6, pen);
        p.circle_filled(mark, 1.7, gold(ui));
        p.add(egui::Shape::line(
            vec![
                mark + vec2(-3.8, 2.7),
                mark + vec2(0., 7.),
                mark + vec2(3.8, 2.7),
            ],
            pen,
        ));
        head.min.x += 21.;
        head.min.x += label(ui, head, "You", text(ui)) + 8.;
        let name = if el.label.trim().is_empty() {
            el.selector.as_str()
        } else {
            &el.label
        };
        label(ui, head, &format!("· on “{name}”"), dim(ui));
        let field = Rect::from_min_max(
            pos2(inner.left(), head.bottom()),
            pos2(inner.right(), inner.bottom() - 34.),
        );
        let mut editor = ui.new_child(UiBuilder::new().id_salt("element-comment").max_rect(field));
        editor.set_clip_rect(field.intersect(ui.clip_rect()));
        let edit = egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut editor, |ui| {
                ui.add(
                    TextEdit::multiline(&mut self.comment)
                        .frame(egui::Frame::NONE)
                        .desired_width(ui.available_width())
                        .desired_rows(3)
                        .char_limit(8192)
                        .hint_text("Comment on this element"),
                )
            })
            .inner;
        if std::mem::take(&mut self.focus_comment) {
            edit.request_focus();
        }
        self.editing |= edit.has_focus();
        let bar = row(inner, inner.bottom() - ROW);
        let send = strip(
            bar,
            (bar.width() - 166.).max(40.),
            (bar.width() - 40.).min(166.),
        );
        let more = strip(bar, 0., 34.);
        if press(ui, more, "Comment options", self.more) {
            self.more = !self.more;
        }
        p.text(
            more.center(),
            Align2::CENTER_CENTER,
            "…",
            FontId::proportional(16.),
            dim(ui),
        );
        let enabled = !self.comment.trim().is_empty();
        let submit = enabled && press(ui, send, "Send element comment", false);
        let ink = if enabled {
            colour(ui, 0x17191d, 0xffffff)
        } else {
            dim(ui)
        };
        p.rect_filled(
            send.shrink2(vec2(0., 3.)),
            5.,
            if enabled { accent(ui) } else { line(ui) },
        );
        star(ui, send.left_center() + vec2(15., 0.), ink);
        label(
            ui,
            strip(send, 29., send.width() - 34.),
            &format!(
                "Send to {}",
                self.driver
                    .as_deref()
                    .filter(|n| !n.starts_with("An "))
                    .unwrap_or("agent")
            ),
            ink,
        );
        let mut cancel = ui.input(|i| i.key_pressed(Key::Escape));
        if self.more {
            let option = Rect::from_min_size(more.left_bottom() - vec2(0., 66.), vec2(142., 34.));
            p.rect(
                option,
                6.,
                raised,
                Stroke::new(1., line(ui)),
                StrokeKind::Inside,
            );
            cancel |= press(ui, option, "Discard comment", false);
            p.text(
                option.center(),
                Align2::CENTER_CENTER,
                "Discard comment",
                FontId::proportional(13.),
                ui.visuals().error_fg_color,
            );
        }
        if submit {
            out.push(WireCommand::ElementComment {
                url: self.url.clone(),
                selector: el.selector.clone(),
                text: self.comment.clone(),
            });
        }
        if submit || cancel {
            self.dismiss_comment();
        }
    }
}
