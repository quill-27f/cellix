//! A browser belongs to one workspace window. WebKit draws only the page.
//! Cellix owns the address, control of the page, comments and evidence.
mod controls;
mod forward;
mod inspect;
mod mac;
use cellix_wire::WireCommand;
use controls::*;
use egui::{Rect, Ui, UiBuilder, vec2};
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
    redirect: String,
    diagnostics: String,
    preview: bool,
}
#[derive(Deserialize)]
struct Element {
    label: String,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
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
    ssh: Option<forward::Tunnel>,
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
    preview: Option<egui::TextureHandle>,
    composing: bool,
    more: bool,
    tab: inspect::Tab,
}

impl Browser {
    pub fn uses_ssh(&self) -> bool {
        self.ssh.is_some()
    }

    pub fn attach_ssh(&mut self, command: &mut std::process::Command) {
        // Old loopback listeners belonged to the previous SSH process.
        // Never reuse its history against some other Mac service.
        if self.web.take().is_some() && self.open {
            self.requested = Some(if self.url.is_empty() {
                "about:blank".into()
            } else {
                self.url.clone()
            });
            self.dismiss_comment();
            self.picked = None;
        }
        self.ssh = Some(forward::Tunnel::attach(command));
    }

    fn navigate(&mut self, web: &mac::Web) {
        let Some(address) = self.requested.as_deref() else {
            return;
        };
        let target = if let Some(ssh) = &mut self.ssh {
            match ssh.poll(address) {
                Ok(Some(url)) => {
                    web.act("ports", &ssh.ports());
                    url
                }
                Ok(None) => return,
                Err(reason) => {
                    self.note = reason;
                    self.requested = None;
                    return;
                }
            }
        } else {
            address.to_string()
        };
        self.requested = None;
        web.act("go", &target);
    }

    #[cfg(feature = "visual")]
    pub fn sample(&mut self, scene: &str) {
        self.sample = true;
        self.tools = scene != "browser";
        self.tab = match scene {
            "browser-elements" => inspect::Tab::Elements,
            "browser-network" => inspect::Tab::Network,
            _ => inspect::Tab::Console,
        };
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
        if let Some(ssh) = &mut self.ssh {
            ssh.cancel();
        }
        self.address = if url == "about:blank" {
            String::new()
        } else {
            url.clone()
        };
        self.driver = driver;
        self.focus_address = url == "about:blank";
        self.requested = Some(url);
    }

    fn take(&mut self, out: &mut Vec<WireCommand>) {
        self.driver = None;
        self.taken = true;
        if let Some(ssh) = &mut self.ssh {
            ssh.cancel();
        }
        self.requested = None;
        out.push(WireCommand::BrowserTaken(true));
        if let Some(web) = &self.web {
            web.act("stop", "");
        }
    }

    fn go(&mut self) {
        match address(&self.address) {
            Some(url) => {
                self.note.clear();
                if let Some(ssh) = &mut self.ssh {
                    ssh.cancel();
                }
                self.requested = Some(url);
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
        let width = (area.width() * 0.59).clamp(420., 980.).min(area.width());
        let mut pane = area;
        pane.min.x = area.right() - width;
        pane = pane.shrink2(vec2(5., 8.));
        if !pane.is_positive() {
            return width;
        }
        let mut ui = parent.new_child(UiBuilder::new().id_salt("browser").max_rect(pane));
        ui.set_clip_rect(pane.intersect(parent.clip_rect()));
        ui.painter().rect(
            pane,
            8.,
            colour(&ui, 0x17191d, 0xffffff),
            egui::Stroke::new(1., line(&ui)),
            egui::StrokeKind::Inside,
        );
        pane = pane.shrink(1.);
        ui.spacing_mut().interact_size.y = 24.;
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
            if self.tools {
                web.act("tools", "1");
            }
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(18));
                eprintln!("WebKit scene did not finish in time");
                std::process::exit(1);
            });
        }
        self.navigate(&web);
        let mut state = web.read();
        if let Some(ssh) = &self.ssh {
            state.url = ssh.original(&state.url);
            state.source = ssh.original(&state.source);
            if let Some(url) = address(&state.redirect) {
                self.address = url;
                self.go();
            }
        }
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
            self.dismiss_comment();
        }
        #[cfg(feature = "visual")]
        if self.sample {
            assert!(state.error.is_empty(), "{}", state.error);
        }
        if !state.error.is_empty() {
            self.note = state.error.clone();
        }
        if !state.element.is_empty() {
            self.picked = serde_json::from_str(&state.element).ok();
            #[cfg(feature = "visual")]
            if self.sample {
                assert_eq!(self.picked.as_ref().unwrap().selector, "#shipment");
                if self.tools && self.tab == inspect::Tab::Console {
                    self.comment = "A row without a weight shows NaN and drops out of the total. Show “—” and count it as missing.".into();
                } else if self.tab != inspect::Tab::Elements {
                    self.picked = None;
                }
            }
            self.composing = self.picked.is_some();
            #[cfg(feature = "visual")]
            if self.sample && self.tab == inspect::Tab::Elements {
                self.composing = false;
            }
            web.act("preview", "");
        }
        if !state.image.is_empty() {
            use base64::Engine;
            if let Ok(png) = base64::engine::general_purpose::STANDARD.decode(&state.image) {
                if state.preview {
                    self.preview = mac::Web::preview(ui.ctx(), &png);
                    self.focus_comment = self.composing;
                    if self.preview.is_none() {
                        self.note = "Could not preview the selected element.".into();
                    }
                } else {
                    out.push(WireCommand::PageEvidence {
                        url: state.source.clone(),
                        png,
                    });
                }
            }
        }
        let title = row(pane, pane.top());
        self.tabs(&ui, title, &state);
        if !self.open {
            if let Some(ssh) = &mut self.ssh {
                ssh.close();
            }
            let ssh = self.ssh.take();
            *self = Self {
                ssh,
                ..Default::default()
            };
            out.push(WireCommand::BrowserTaken(false));
            return 0.;
        }
        let toolbar = row(pane, title.bottom());
        self.toolbar(&mut ui, toolbar, &state, &web, was_editing);
        let mut page = pane;
        page.min.y = toolbar.bottom();
        if self.taken || self.driver.is_some() {
            let bar = row(pane, page.top());
            self.driving(&ui, bar, &web, out);
            page.min.y = bar.bottom();
        }
        let status = if !self.note.is_empty() {
            &self.note
        } else if self.requested.is_some() && self.ssh.is_some() {
            "Forwarding the port over SSH…"
        } else {
            ""
        };
        if !status.is_empty() {
            let bar = row(pane, page.top());
            label(&ui, bar.shrink2(vec2(12., 0.)), status, dim(&ui));
            ui.interact(bar, ui.scope_id().with("status"), egui::Sense::hover())
                .on_hover_text(status);
            page.min.y = bar.bottom();
        }
        if self.tools && page.height() > 180. {
            let mut dock = page;
            dock.min.y = page.bottom() - 150.;
            self.dock(&mut ui, dock, &state, &web);
            page.max.y = dock.top();
        }
        page = page.intersect(ui.clip_rect());
        if page.width() >= 10. && page.height() >= 10. {
            if self.focus_comment {
                web.act("unfocus", "");
            }
            let frozen = self.composing && self.preview.is_some();
            if !frozen && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) {
                web.place(ui.ctx(), page);
            }
            if let Some(preview) = &self.preview {
                ui.painter().image(
                    preview.id(),
                    page,
                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    egui::Color32::WHITE,
                );
                if self.composing && page.height() > 30. {
                    self.card(&mut ui, page, out);
                }
                #[cfg(feature = "visual")]
                if self.sample && (!self.tools || !state.diagnostics.is_empty()) {
                    crate::visual::browser_capture(ui.ctx());
                }
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(
            if state.busy || state.picking || self.requested.is_some() {
                50
            } else {
                500
            },
        ));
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
        check_request(false);
    }

    pub(crate) fn check_request(remote: bool) {
        use crate::{
            cellix_view::{CellixView, fake},
            wire_link::Link,
        };
        use cellix_wire::{ClientMsg, ServerMsg};
        use std::{io::Write, os::unix::net::UnixStream};
        let ctx = egui::Context::default();
        let mut view = CellixView::new(None, remote);
        if remote {
            let mut command = std::process::Command::new("ssh");
            command.args(["-T", "work", "cellix attach --stdio"]);
            view.browser.attach_ssh(&mut command);
            assert!(command.get_args().any(|a| a == "ControlMaster=yes"));
            assert_eq!(command.get_args().last().unwrap(), "cellix attach --stdio");
        }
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

    pub(crate) fn check_card() {
        use egui::{Context, Event, Pos2, RawInput, pos2};
        let ctx = Context::default();
        crate::style::install(&ctx);
        let mut b=Browser {
            picked:serde_json::from_str(r##"{"selector":"#weight","label":"Bramley 3","x":0.04,"y":0.20,"w":0.92,"h":0.08,"box":"406 × 33","font":"14px Inter","color":"black","background":"white"}"##).ok(),
            url:"http://localhost:5173/harvest".into(),
            driver:Some("Claude Code".into()),
            composing:true,
            focus_comment:true,
            ..Default::default()
        };
        let page = Rect::from_min_size(Pos2::ZERO, vec2(440., 400.));
        let mut out = Vec::new();
        let frame = |b: &mut Browser, out: &mut Vec<WireCommand>, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(page),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if b.composing {
                        b.card(ui, page, out);
                    }
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut b, &mut out, Vec::new());
        frame(
            &mut b,
            &mut out,
            vec![Event::Text("Count missing rows".into())],
        );
        assert_eq!(b.comment, "Count missing rows");
        assert!(out.is_empty());
        // Below the element in this narrow pane, with its bottom action at
        // y = 112 (row end) + 40 (row and gap) + 134 (card) - 25 (button centre).
        let pos = pos2(332., 261.);
        frame(&mut b, &mut out, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                &mut b,
                &mut out,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_eq!(
            out,
            vec![WireCommand::ElementComment {
                url: b.url.clone(),
                selector: "#weight".into(),
                text: "Count missing rows".into()
            }]
        );
        assert!(!b.composing);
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
