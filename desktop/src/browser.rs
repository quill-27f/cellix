//! A browser belongs to one workspace window. WebKit draws only the page.
//! Cellix owns the address, control of the page, comments and evidence.
mod mac;
use cellix_wire::WireCommand;
use egui::{Button, Key, Rect, TextEdit, Ui, UiBuilder, vec2};
pub(crate) use mac::in_window;
use serde::Deserialize;
use std::time::Duration;

#[derive(Default, Deserialize)]
#[serde(default)]
struct State {
    url: String,
    title: String,
    back: bool,
    forward: bool,
    busy: bool,
    picking: bool,
    error: String,
    element: String,
    image: String,
    source: String,
}
#[derive(Deserialize)]
struct Element {
    selector: String,
    #[serde(rename = "box")]
    size: String,
    font: String,
    color: String,
    background: String,
}

fn address(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    if text == "about:blank" {
        return Some(text.into());
    }
    let mut input = text.to_owned();
    if !text.contains("://") {
        let local = text.starts_with("localhost:")
            || text.starts_with("127.0.0.1:")
            || text.starts_with("[::1]:");
        if text.contains(':') && !local {
            return None;
        }
        input = format!("{}://{text}", if local { "http" } else { "https" });
    }
    let parsed = url::Url::parse(&input).ok()?;
    (matches!(parsed.scheme(), "http" | "https")
        && parsed.host_str().is_some()
        && parsed.username().is_empty()
        && parsed.password().is_none())
    .then(|| parsed.into())
}

#[derive(Default)]
pub struct Browser {
    web: Option<mac::Web>,
    open: bool,
    driver: Option<String>,
    taken: bool,
    requested: Option<String>,
    address: String,
    url: String,
    note: String,
    tools: bool,
    picked: Option<Element>,
    comment: String,
    editing: bool,
    focus_address: bool,
    focus_comment: bool,
    #[cfg(feature = "visual")]
    sample: bool,
    #[cfg(feature = "visual")]
    preview: Option<egui::TextureHandle>,
}

impl Browser {
    #[cfg(feature = "visual")]
    pub fn sample(&mut self, inspect: bool) {
        self.sample = true;
        self.tools = inspect;
        self.requested = None;
    }

    pub fn request(&mut self, url: String, driver: Option<String>) {
        if driver.is_some() && self.taken {
            return;
        }
        self.open = true;
        self.note.clear();
        if url == "about:blank" && self.web.is_some() {
            self.focus_address = true;
            return;
        }
        let Some(url) = address(&url) else {
            self.note = "Only HTTP and HTTPS pages can open here".into();
            return;
        };
        self.driver = driver;
        self.focus_address = url == "about:blank";
        self.requested = Some(url);
    }

    fn take(&mut self, out: &mut Vec<WireCommand>) {
        self.driver = None;
        self.taken = true;
        self.requested = None;
        out.push(WireCommand::BrowserTaken(true));
        if let Some(web) = &self.web {
            web.act("stop", "");
        }
    }

    fn go(&mut self, web: &mac::Web) {
        match address(&self.address) {
            Some(url) => {
                self.note.clear();
                web.act("go", &url);
            }
            None => self.note = "Enter an HTTP or HTTPS address without credentials".into(),
        }
    }

    pub fn taken(&self) -> bool {
        self.taken
    }

    pub fn editing(&self) -> bool {
        self.open && self.editing
    }

    /// Reserve the pane before the grid requests its columns. Return just
    /// the width used, leaving the rest to the ordinary workspace.
    pub fn show(&mut self, parent: &mut Ui, area: Rect, out: &mut Vec<WireCommand>) -> f32 {
        if !self.open || !area.is_positive() {
            return 0.;
        }
        // The key which submits an address still belongs to this pane
        // after TextEdit surrenders focus on Enter.
        let was_editing = self.editing;
        self.editing = false;
        let width = (area.width() * 0.43).clamp(420., 780.).min(area.width());
        let mut pane = area;
        pane.min.x = area.right() - width;
        let mut ui = parent.new_child(
            UiBuilder::new()
                .id_salt("browser")
                .max_rect(pane.shrink(10.)),
        );
        ui.set_clip_rect(pane.intersect(parent.clip_rect()));
        ui.spacing_mut().interact_size.y = 30.;
        ui.spacing_mut().button_padding = vec2(8., 6.);
        ui.spacing_mut().item_spacing = vec2(8., 8.);
        #[cfg(feature = "visual")]
        let start_sample = self.sample && self.web.is_none();
        let Some(web) = self.web.take().or_else(mac::Web::new) else {
            ui.label("The browser needs a Desktop window.");
            if ui.button("Close").clicked() {
                self.open = false;
            }
            return width;
        };
        #[cfg(feature = "visual")]
        if start_sample {
            web.load_sample();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(18));
                eprintln!("WebKit scene did not finish in time");
                std::process::exit(1);
            });
        }
        if let Some(url) = self.requested.take() {
            self.address = if url == "about:blank" {
                String::new()
            } else {
                url.clone()
            };
            web.act("go", &url);
        }
        let state = web.read();
        #[cfg(feature = "visual")]
        if self.sample {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            // A click in the native page is consumed by WebKit. A press
            // eframe saw belongs to Desktop, so restore its keyboard too.
            web.act("unfocus", "");
        }
        if self.url != state.url {
            self.note.clear();
            self.url = state.url.clone();
            if !self.url.is_empty() && self.url != "about:blank" {
                self.address = self.url.clone();
            }
            self.picked = None;
            self.comment.clear();
        }
        #[cfg(feature = "visual")]
        if self.sample {
            assert!(state.error.is_empty(), "{}", state.error);
        }
        if !state.error.is_empty() {
            self.note = state.error;
        }
        if !state.element.is_empty() {
            self.picked = serde_json::from_str(&state.element).ok();
            #[cfg(feature = "visual")]
            if self.sample {
                assert_eq!(self.picked.as_ref().unwrap().selector, "#shipment");
                if self.tools {
                    self.comment = "Show the number of baskets on this button.".into();
                } else {
                    self.picked = None;
                }
            }
            self.focus_comment = self.picked.is_some();
        }
        if !state.image.is_empty() {
            use base64::Engine;
            if let Ok(png) = base64::engine::general_purpose::STANDARD.decode(&state.image) {
                #[cfg(feature = "visual")]
                if self.sample {
                    self.preview = Some(mac::Web::preview(ui.ctx(), &png));
                }
                out.push(WireCommand::PageEvidence {
                    url: state.source,
                    png,
                });
            }
        }
        ui.horizontal(|ui| {
            ui.strong("Browser");
            let room = (ui.available_width() - 42.).max(0.);
            ui.add_sized([room, 30.], egui::Label::new(&state.title).truncate());
            if ui
                .add_sized([30., 30.], Button::new("×"))
                .on_hover_text("Close browser")
                .clicked()
            {
                self.open = false;
                self.driver = None;
                self.taken = false;
                self.picked = None;
                self.url.clear();
                self.address.clear();
                self.note.clear();
                self.comment.clear();
                out.push(WireCommand::BrowserTaken(false));
            }
        });
        if !self.open {
            self.tools = false;
            self.focus_address = false;
            self.focus_comment = false;
            return 0.;
        }
        if let Some(name) = self.driver.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{name} is driving this page"));
                if ui.button("Take over").clicked() {
                    self.take(out);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(state.back, Button::new("←"))
                .on_hover_text("Back")
                .clicked()
            {
                web.act("back", "");
            }
            if ui
                .add_enabled(state.forward, Button::new("→"))
                .on_hover_text("Forward")
                .clicked()
            {
                web.act("forward", "");
            }
            if ui.button("↻").on_hover_text("Reload").clicked() {
                web.act("reload", "");
            }
            let edit = ui.add(
                TextEdit::singleline(&mut self.address)
                    .hint_text("Enter a page address")
                    .desired_width((ui.available_width() - 48.).max(60.)),
            );
            if std::mem::take(&mut self.focus_address) {
                edit.request_focus();
            }
            self.editing |= edit.has_focus()
                || (was_editing && edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
            let go = ui.button("Go").clicked();
            if go || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.go(&web);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let loaded = self.url.starts_with("https://") || self.url.starts_with("http://");
            if ui
                .add_enabled(
                    loaded,
                    Button::new(if state.picking {
                        "Cancel pick"
                    } else {
                        "Comment"
                    }),
                )
                .on_hover_text("Select an element on the page")
                .clicked()
            {
                web.act(if state.picking { "cancel" } else { "pick" }, "");
            }
            if ui
                .add_enabled(loaded && !state.busy, Button::new("Screenshot"))
                .on_hover_text("Attach screenshot as evidence")
                .clicked()
            {
                web.act("capture", "");
            }
            if ui.selectable_label(self.tools, "DevTools").clicked() {
                self.tools = !self.tools;
                web.act("tools", if self.tools { "1" } else { "0" });
            }
            if self.taken && ui.button("Let agent drive").clicked() {
                self.taken = false;
                out.push(WireCommand::BrowserTaken(false));
            }
        });
        if self.tools {
            ui.horizontal_wrapped(|ui| {
                let label = if self.picked.is_some() {
                    "Inspect another element"
                } else {
                    "Inspect element"
                };
                if ui
                    .add_enabled(!state.picking && !state.busy, Button::new(label))
                    .clicked()
                {
                    web.act("pick", "");
                }
                if self.picked.is_none() && !state.picking {
                    ui.label("Select an element to see its style and size.");
                }
            });
        }
        if state.picking {
            ui.label("Click an element in the page.");
        }
        if !self.note.is_empty() {
            ui.add(egui::Label::new(&self.note).truncate())
                .on_hover_text(&self.note);
        }
        if self.focus_comment {
            web.act("unfocus", "");
        }
        if let Some(element) = &self.picked {
            ui.add(egui::Label::new(egui::RichText::new(&element.selector).monospace()).truncate());
            if self.tools {
                ui.label(format!("{}  ·  {}", element.size, element.font));
                ui.label(format!("{} on {}", element.color, element.background));
            }
            let edit = ui.add(
                TextEdit::multiline(&mut self.comment)
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .hint_text("Comment on this element"),
            );
            if std::mem::take(&mut self.focus_comment) {
                edit.request_focus();
            }
            self.editing |= edit.has_focus();
            let mut clear = false;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.comment.trim().is_empty(),
                        Button::new("Send to agent"),
                    )
                    .clicked()
                {
                    out.push(WireCommand::ElementComment {
                        url: self.url.clone(),
                        selector: element.selector.clone(),
                        text: self.comment.clone(),
                    });
                    clear = true;
                }
                clear |= ui.button("Cancel").clicked();
            });
            if clear {
                self.comment.clear();
                self.picked = None;
            }
        }
        let page = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) && page.is_positive() {
            web.place(ui.ctx(), page);
            #[cfg(feature = "visual")]
            if self.sample {
                if !state.element.is_empty() {
                    web.act("capture", "");
                }
                // The framebuffer contains only GL pixels. Composite the
                // native page's actual snapshot at the same rectangle.
                if let Some(preview) = &self.preview {
                    ui.painter().image(
                        preview.id(),
                        page,
                        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                    if !state.image.is_empty() {
                        crate::visual::browser_capture(ui.ctx());
                    }
                }
            }
        }
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if state.busy || state.picking {
                50
            } else {
                500
            }));
        self.web = Some(web);
        width
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[test]
    fn address_bar_accepts_web_pages_and_local_servers_only() {
        assert_eq!(
            address("localhost:8000/test").as_deref(),
            Some("http://localhost:8000/test")
        );
        assert_eq!(
            address("example.test").as_deref(),
            Some("https://example.test/")
        );
        for bad in [
            "javascript:alert(1)",
            "file:///tmp/other",
            "https://me:password@example.test",
            "data:text/html,hi",
            "https://example.test/\nabc",
        ] {
            assert!(address(bad).is_none());
        }
    }

    #[test]
    fn reconnecting_a_desktop_view_keeps_control_of_its_page() {
        use crate::{
            cellix_view::{CellixView, fake},
            wire_link::Link,
        };
        use cellix_wire::{ClientMsg, ServerMsg};
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = egui::Context::default();
        let mut view = CellixView::new(None, false);
        let mut first = None;
        for generation in 1..=2 {
            let (client, mut server) = UnixStream::pair().unwrap();
            server
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let link = Link::over(
                client.try_clone().unwrap(),
                client,
                generation,
                view.options(false),
                view.waker(),
            );
            view.connect(link, None);
            let url = format!("https://example.test/{generation}");
            server
                .write_all(&fake::bytes(&[
                    fake::welcome(&"a".repeat(32)),
                    ServerMsg::Browser {
                        url: url.clone(),
                        driver: Some("Codex".into()),
                    },
                    fake::frame(&fake::grid("code"), 1),
                ]))
                .unwrap();
            fake::until(&mut view, &ctx, |v, _| !v.stale());
            let mut next = || {
                let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut server).unwrap()
                else {
                    panic!("expected a message")
                };
                cellix_wire::decode::<ClientMsg>(&bytes).unwrap()
            };
            assert!(matches!(next(),ClientMsg::Hello(hello) if hello.caps.browser));
            if generation == 1 {
                assert_eq!(view.browser.requested, Some(url));
                view.browser.take(&mut Vec::new());
                first = Some(server);
            } else {
                assert_eq!(next(), ClientMsg::Command(WireCommand::BrowserTaken(true)));
                assert!(view.browser.requested.is_none());
            }
        }
        drop(first);
    }

    pub(crate) fn check_takeover() {
        let mut b = Browser::default();
        b.request("https://example.test/a".into(), Some("Codex".into()));
        assert_eq!(b.driver.as_deref(), Some("Codex"));
        let mut commands = Vec::new();
        b.take(&mut commands);
        assert_eq!(commands, vec![WireCommand::BrowserTaken(true)]);
        b.request("https://example.test/b".into(), Some("Codex".into()));
        assert!(b.requested.is_none());
        assert!(b.driver.is_none());
        b.request("https://example.test/c".into(), None);
        assert_eq!(b.requested.as_deref(), Some("https://example.test/c"));
    }
}
