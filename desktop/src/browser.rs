//! A browser belongs to one workspace window. Chromium draws the page.
//! Cellix owns the address, control of the page, comments and evidence.
mod chromium;
pub(crate) mod controls;
pub(crate) mod drive;
#[cfg(feature = "visual")]
pub(crate) mod fixture;
pub(crate) mod forward;
mod inspect;
mod mac;
pub(crate) mod market;
#[cfg(any(test, not(feature = "visual")))]
pub(crate) mod migration;
pub(crate) mod remote;
pub(crate) mod tabs;
use cellix_wire::WireCommand;
use controls::*;
use egui::{Rect, Ui, UiBuilder, vec2};
#[cfg(any(debug_assertions, feature = "visual"))]
pub(crate) use mac::development_bundle;
pub(crate) use mac::{check_package, check_webkit, in_window, shutdown};
use serde::Deserialize;
use std::time::Duration;

#[derive(Default, Deserialize)]
#[serde(default)]
struct State {
    generation: u64,
    answer: Option<drive::Answer>,
    url: String,
    title: String,
    icon: Option<String>,
    back: bool,
    forward: bool,
    busy: bool,
    first: bool,
    progress: f32,
    secure: bool,
    shortcut: String,
    action_left: Option<f32>,
    native_actions: bool,
    found: Option<bool>,
    matches: u32,
    ordinal: u32,
    download: String,
    install: String,
    popup: bool,
    closed: bool,
    cleared: bool,
    human: bool,
    picking: bool,
    error: String,
    element: String,
    image: String,
    source: String,
    redirect: String,
    resource: String,
    diagnostics: String,
    preview: bool,
}
impl State {
    /// Whether an agent's action must wait: a page is loading, or this is still the blank page a
    /// new tab opens on, which the action never takes for the page it asked for. The person's
    /// toolbar shows only `busy`: a tab that was asked for nothing is not loading.
    fn waiting(&self) -> bool {
        self.busy || self.first
    }
}

/// Whether a text box inside `pane` has the keyboard.
fn holds_keys(ctx: &egui::Context, pane: Rect) -> bool {
    ctx.text_edit_focused()
        && ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| pane.intersects(r.rect))
}

/// What the browser pane does about the keyboard, decided in one place for every text box it
/// draws, so none can forget to say it holds the keys (#extension link box, 0.39.2).
#[derive(Default)]
pub(crate) struct PaneKeys {
    /// The tab a text box in the pane had the keys in, while one does.
    held: Option<usize>,
}

/// What a frame's look at the keyboard asks of the pane.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Keys {
    /// Nothing: the keys are the page's or the workspace's.
    Leave,
    /// A text box in the pane holds them. `unfocus` is set the frame it first does, when
    /// Chromium must let go of them; a page being typed in is never unfocused otherwise.
    Hold { unfocus: bool },
}

impl PaneKeys {
    /// Looked at once a frame, after the pane is drawn: `open` is whether the pane still is,
    /// `tab` the tab in front. A box that had the keys when the pane closes or its tab changes
    /// gives them back, so a stale focus can't hold them from the workspace.
    pub(crate) fn frame(
        &mut self,
        ctx: &egui::Context,
        pane: Rect,
        open: bool,
        tab: usize,
    ) -> Keys {
        if self.held.is_some_and(|held| !open || held != tab) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            self.held = None;
        }
        if !open || !holds_keys(ctx, pane) {
            // A single-line edit surrenders focus on Enter. Keep that same
            // press out of the workspace, then return the keys next frame.
            let submitted = self.held.is_some() && ctx.input(|i| i.key_pressed(egui::Key::Enter));
            self.held = None;
            if submitted {
                return Keys::Hold { unfocus: false };
            }
            return Keys::Leave;
        }
        let unfocus = self.held.is_none();
        self.held = Some(tab);
        Keys::Hold { unfocus }
    }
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
    keys: PaneKeys,
    pending: Option<drive::Pending>,
    answers: Vec<WireCommand>,
    page: Page,
    others: Vec<Page>,
    index: usize,
    serial: u64,
    ssh: Option<forward::Tunnel>,
    remote: Option<remote::Remote>,
    profile: String,
    machine: String,
    extensions_note: bool,
    project: std::path::PathBuf,
    open: bool,
    expanded: bool,
    options: bool,
    extensions: market::Panel,
    closing: bool,
    taken: bool,
    pub(super) reduce_motion: bool,
}

#[derive(Default)]
pub struct Page {
    /// The address this tab is really on (a forwarded port when over SSH).
    local: String,
    generation: u64,
    once: Option<String>,
    activity: String,
    id: u64,
    web: Option<std::rc::Rc<mac::Web>>,
    actions: bool,
    title: String,
    icon: Option<egui::TextureHandle>,
    zoom: i32,
    finding: bool,
    focus_find: bool,
    query: String,
    failed: bool,
    driver: Option<String>,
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
    error_sample: bool,
    #[cfg(feature = "visual")]
    emulating_sample: bool,
    preview: Option<egui::TextureHandle>,
    composing: bool,
    more: bool,
    tab: inspect::Tab,
}

impl Browser {
    /// Established SSH forwards as (remote port, local port); empty off SSH.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn forwards(&self) -> Vec<(u16, u16)> {
        self.ssh
            .as_ref()
            .map_or_else(Vec::new, forward::Tunnel::forwards)
    }

    /// Start stopping a remote port's forward. It stays listed, and allowed,
    /// until SSH has cancelled it; `settle_forwards` finishes the stop.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn stop_forward(&mut self, remote_port: u16) {
        if let Some(ssh) = &mut self.ssh {
            ssh.stop(remote_port);
        }
    }

    /// Finish stops that were started, each frame. True when the list of
    /// forwards changed.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn settle_forwards(&mut self) -> bool {
        let Some(ssh) = &mut self.ssh else {
            return false;
        };
        let changed = ssh.settle();
        if changed {
            let ports = ssh.ports();
            if let Some(web) = &self.web {
                web.act("ports", &ports);
            }
        }
        changed
    }

    /// Why a stop was refused, once: SSH kept the forward and it is still listed.
    #[allow(dead_code)] // Used by the Ports list (#110); drop with it.
    pub fn take_stop_error(&mut self) -> Option<String> {
        self.ssh.as_mut().and_then(forward::Tunnel::stop_error)
    }

    /// The forward for a page's address as the browser's own navigation asks for it.
    #[cfg(all(test, unix, feature = "cli-smoke"))]
    pub(crate) fn forward_for_test(&mut self, address: &str) -> Result<Option<String>, String> {
        self.ssh.as_mut().expect("a tunnel").poll(address)
    }

    pub fn uses_ssh(&self) -> bool {
        self.ssh.is_some()
    }

    pub fn attach_ssh(&mut self, command: &mut std::process::Command) {
        let args: Vec<_> = command.get_args().collect();
        let destination = args
            .get(args.len().saturating_sub(2))
            .copied()
            .unwrap_or_default()
            .to_owned();
        let label = destination
            .to_string_lossy()
            .rsplit('@')
            .next()
            .unwrap_or_default()
            .to_owned();
        self.attach_to(&destination, &label, || forward::Tunnel::attach(command));
    }

    /// A workspace reached over its Vitrine console alone: its forwards are served through the
    /// console's door (#179), with cookies kept apart per machine as over SSH.
    pub fn attach_console(&mut self, machine: &str, door: crate::door::Door) {
        let destination = std::ffi::OsString::from(format!("vitrine-console:{machine}"));
        self.attach_to(&destination, machine, || forward::Tunnel::console(door));
    }

    fn attach_to(
        &mut self,
        destination: &std::ffi::OsStr,
        label: &str,
        tunnel: impl FnOnce() -> forward::Tunnel,
    ) {
        self.detach_profile();
        // Old loopback listeners belonged to the previous SSH process.
        // Never reuse its history against some other Mac service.
        for page in self.others.iter_mut().chain([&mut self.page]) {
            if page.web.take().is_some() {
                if page.requested.is_none() && !page.url.is_empty() {
                    page.requested = Some(page.url.clone());
                }
                page.picked = None;
                page.composing = false;
                page.preview = None;
                page.focus_comment = false;
            }
        }
        // Keep localhost cookies from different machines in separate stores.
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(destination.as_encoded_bytes()));
        self.profile = format!(
            "{}-{}-4{}-8{}-{}",
            &hash[..8],
            &hash[8..12],
            &hash[13..16],
            &hash[17..20],
            &hash[20..32]
        );
        self.use_remote_profile(label);
        self.ssh = Some(tunnel());
    }

    fn use_remote_profile(&mut self, machine: &str) {
        let mut remote = remote::Remote::new(&self.profile);
        if !machine.is_empty()
            && machine.chars().count() <= 24
            && !machine.contains(char::is_control)
        {
            remote.notice = format!("Nothing from {machine}’s browsing is saved on this Mac.");
            self.machine = machine.into();
        }
        self.remote = Some(remote);
    }

    fn navigate(&mut self, web: &mac::Web) {
        let Some(address) = self.page.requested.as_deref() else {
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
                    self.failed = true;
                    self.note = reason;
                    self.requested = None;
                    return;
                }
            }
        } else {
            address.to_string()
        };
        if let Some(remote) = &self.remote {
            remote.seed(web, address, &target);
        }
        self.requested = None;
        web.act("go", &target);
    }

    #[cfg(feature = "visual")]
    pub fn sample(&mut self, scene: &str) {
        self.sample = true;
        if scene.starts_with("browser-remote") {
            self.profile = "43c39ea5-1c0c-4138-8325-9119085b5136".into();
            self.use_remote_profile("dev");
        }
        if !scene.contains("-approval") {
            self.pending = None;
            self.activity = "· opened a tab".into();
        }
        self.options = scene == "browser-options";
        if scene.starts_with("browser-extensions") {
            self.driver = None;
            self.extensions.sample(scene.contains("review"));
        }
        self.error_sample = scene == "browser-error";
        self.emulating_sample = scene.starts_with("browser-emulating");
        if self.error_sample {
            self.address = "http://127.0.0.1:1/".into();
            self.driver = None;
        }
        self.tools = matches!(
            scene,
            "browser-inspect" | "browser-network" | "browser-elements"
        );
        if scene == "browser-find-light" {
            self.finding = true;
            self.query = "Bramley".into();
        }
        self.tab = match scene {
            "browser-elements" => inspect::Tab::Elements,
            "browser-network" => inspect::Tab::Network,
            _ => inspect::Tab::Console,
        };
        self.requested = None;
    }

    /// Clear was pressed. Resetting the page takes over its DevTools connection, which ends an
    /// action in progress, so the person and the agent are both told.
    fn cleared(&mut self, acting: bool) {
        if acting {
            self.note = "Cleared; the agent's action was stopped".into();
        }
    }

    pub fn request(&mut self, url: String, driver: Option<String>) {
        if let Some(name) = driver {
            self.legacy_open(url, name);
            return;
        }
        if url == "about:blank" && self.id != 0 {
            self.open = true;
            self.focus_address = self.url.is_empty() || self.url == "about:blank";
            return;
        }
        self.new_tab();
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
        self.driver = None;
        self.focus_address = url == "about:blank";
        self.requested = Some(url);
    }

    fn take(&mut self, out: &mut Vec<WireCommand>) {
        self.interrupt("The person took over the browser");
        for page in self.others.iter_mut().chain([&mut self.page]) {
            if page.driver.take().is_some() {
                page.requested = None;
                if let Some(web) = &page.web {
                    web.act("stop", "");
                }
            }
        }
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
        self.interrupt("The person changed the address");
        match address(&self.address) {
            Some(url) => {
                self.note.clear();
                self.failed = false;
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
        let width = self.show_pane(parent, area, out);
        // One rule for every text box this pane draws, so none can forget to say it holds the
        // keys: the extensions panel's link box did, and the workspace took them back each frame,
        // so it could be neither clicked into nor typed in. Chromium lets go of them the frame a
        // box takes them, as it does for the address and find boxes.
        let open = self.open && width > 0.;
        match self.keys.frame(parent.ctx(), area, open, self.index) {
            Keys::Hold { unfocus } => {
                self.editing = true;
                if unfocus && let Some(web) = &self.web {
                    web.act("unfocus", "");
                }
            }
            Keys::Leave => {}
        }
        width
    }

    fn show_pane(&mut self, parent: &mut Ui, area: Rect, out: &mut Vec<WireCommand>) -> f32 {
        if !self.open || !area.is_positive() {
            return 0.;
        }
        if std::mem::take(&mut self.closing) {
            self.close_tab(self.index, out);
            if !self.open {
                return 0.;
            }
        }
        // The key which submits an address still belongs to this pane
        // after TextEdit surrenders focus on Enter.
        let was_editing = self.editing;
        self.editing = false;
        let width = if self.expanded {
            area.width()
        } else {
            (area.width() * 0.59).clamp(420., 980.).min(area.width())
        };
        let mut pane = area;
        pane.min.x = area.right() - width;
        pane = pane.shrink2(vec2(5., 8.));
        if !pane.is_positive() {
            return width;
        }
        let mut ui = parent.new_child(UiBuilder::new().id_salt("browser").max_rect(pane));
        ui.set_clip_rect(pane.intersect(parent.clip_rect()));
        let driving = self.driver.is_some() && !self.taken && !self.asking();
        if driving {
            let ink = agent_ink(&ui);
            for (offset, alpha) in [(4., 0.06), (2.5, 0.10), (1., 0.16)] {
                parent.painter().rect_filled(
                    pane.expand(offset),
                    8. + offset,
                    ink.gamma_multiply(alpha),
                );
            }
        }
        let edge = if driving {
            agent_ink(&ui).gamma_multiply(0.52)
        } else {
            line(&ui)
        };
        ui.painter().rect(
            pane,
            8.,
            colour(&ui, 0x17191d, 0xffffff),
            egui::Stroke::new(1., edge),
            egui::StrokeKind::Inside,
        );
        pane = pane.shrink(1.);
        ui.spacing_mut().interact_size.y = 24.;
        ui.spacing_mut().button_padding = vec2(8., 6.);
        ui.spacing_mut().item_spacing = vec2(8., 8.);
        let mut title = row(pane, pane.top());
        title.set_height(27.);
        self.tabs(&ui, title, out);
        if !self.open {
            return 0.;
        }
        let mut ui = ui.new_child(UiBuilder::new().id_salt(self.id).max_rect(pane));
        #[cfg(feature = "visual")]
        let start_sample = self.sample && self.web.is_none();
        if let Some(remote) = &self.remote
            && self.web.is_none()
            && remote.loading()
        {
            ui.label(remote.status());
            return width;
        }
        let Some(web) = self.web.take().or_else(|| {
            let web = mac::Web::new(&self.profile)?;
            if self.profile.is_empty() && self.actions {
                web.act("action-toolbar", "");
            }
            if let Some(remote) = &self.remote {
                remote.restore(&web);
            }
            Some(std::rc::Rc::new(web))
        }) else {
            ui.label("The browser needs a Desktop window.");
            if ui.button("Close").clicked() {
                self.open = false;
            }
            return width;
        };
        #[cfg(feature = "visual")]
        if start_sample {
            if self.error_sample {
                web.act("go", &self.address);
            } else {
                web.load_sample();
            }
            if self.emulating_sample {
                web.emulate_sample();
            }
            if self.tools {
                web.act("tools", "1");
            }
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(18));
                eprintln!("Chromium scene did not finish in time");
                std::process::exit(1);
            });
        }
        if !self.asking() {
            self.navigate(&web);
        }
        let mut state = web.read();
        // The store page's own install button: its package was cancelled in page.mm, and the
        // person gets Cellix's review of that extension, as for Install.
        if !state.install.is_empty() && self.profile.is_empty() {
            self.extensions.review_from_page(&state.install);
            self.extensions.open = true;
        }
        // An auth popup belongs to the engine that owns its opener,
        // even if an extension was added while the page was open.
        self.actions = state.native_actions;
        if state.cleared
            && let Some(remote) = &self.remote
        {
            remote.clear();
            ui.ctx().request_repaint();
            return width;
        }
        let actual = state.url.clone();
        self.page.local = actual.clone();
        if state.human && !self.taken {
            // The native handler has already cancelled queued CDP input.
            // Leave the person's click (and any navigation it started) alone.
            self.take(out);
        }
        if state.closed || state.shortcut == "close" {
            self.web = Some(web);
            self.close_tab(self.index, out);
            return if self.open { width } else { 0. };
        }
        if state.popup || state.shortcut == "new" {
            let child = if state.popup { web.popup() } else { None };
            self.web = Some(web);
            self.new_tab();
            self.focus_address = child.is_none();
            self.web = child.map(std::rc::Rc::new);
            ui.ctx().request_repaint();
            return width;
        }
        if state.shortcut == "hide" {
            self.web = Some(web);
            self.toggle();
            return 0.;
        }
        if let Some(icon) = &state.icon {
            use base64::Engine;
            self.icon = base64::engine::general_purpose::STANDARD
                .decode(icon)
                .ok()
                .and_then(|png| mac::Web::preview(ui.ctx(), &png));
        }
        if !state.title.is_empty() {
            self.title = state.title.clone();
        }
        match state.shortcut.as_str() {
            "location" => self.focus_address = true,
            "find" => self.start_find(),
            "plus" => self.zoom_by(&web, 1),
            "minus" => self.zoom_by(&web, -1),
            "reset" => self.zoom_by(&web, 0),
            "next" | "previous" => web.act(&state.shortcut, &self.query),
            _ => {}
        }
        if self.focus_find || self.focus_address {
            web.act("unfocus", "");
        }
        if let Some(ssh) = &mut self.ssh {
            // Forwarded ports an open tab is on stay reserved for as long as it is.
            ssh.pages_on(
                std::iter::once(self.page.local.as_str())
                    .chain(self.others.iter().map(|p| p.local.as_str())),
            );
            if !state.resource.is_empty() {
                if self.page.requested.is_some() {
                    web.act("resource", "");
                } else {
                    match ssh.resource(&state.url, &state.resource) {
                        Ok(Some(url)) => {
                            web.act("ports", &ssh.ports());
                            web.act("resource", &url);
                        }
                        Ok(None) => ui.ctx().request_repaint_after(Duration::from_millis(20)),
                        Err(why) => {
                            web.act("resource", "");
                            self.page.note = why;
                        }
                    }
                }
            }
            state.url = ssh.original(&state.url);
            state.source = ssh.original(&state.source);
            if let Some(url) = address(&state.redirect) {
                self.address = url;
                self.go();
            }
        }
        #[cfg(feature = "visual")]
        if self.sample {
            // The offline Orchard fixture stands in for the pending site.
            // Keep the address and trust indicator on the requested origin.
            if self.asking() && self.address.starts_with("http://localhost:") {
                state.url = self.address.clone();
                state.secure = false;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }
        if ui.input(|i| i.pointer.any_pressed()) {
            // A click in the native page is consumed by Chromium. A press
            // eframe saw belongs to Desktop, so restore its keyboard too.
            web.act("unfocus", "");
        }
        if self.url != state.url {
            self.note.clear();
            self.failed = false;
            self.url = state.url.clone();
            if !self.url.is_empty() && self.url != "about:blank" {
                if let Some(remote) = &self.remote {
                    remote.visit(&self.url);
                }
                self.address = self.url.clone();
            }
            self.picked = None;
            self.dismiss_comment();
        }
        #[cfg(feature = "visual")]
        if self.sample && !self.error_sample {
            assert!(state.error.is_empty(), "{}", state.error);
        }
        if !state.error.is_empty() {
            self.failed = true;
            self.note = state.error.clone();
        }
        self.drive(&web, &state, &actual);
        if std::mem::take(&mut self.closing) {
            // Complete a requested close before accepting another tab ID.
            self.web = Some(web);
            self.close_tab(self.index, out);
            ui.ctx().request_repaint();
            return if self.open { width } else { 0. };
        }
        if !state.element.is_empty() {
            self.picked = serde_json::from_str(&state.element).ok();
            #[cfg(feature = "visual")]
            if self.sample {
                assert_eq!(self.picked.as_ref().unwrap().selector, "#shipment");
                eprintln!("Browser scene selected the shipment, requesting its preview");
                if self.finding {
                    web.act("find", &self.query);
                }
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
        let mut toolbar = row(pane, title.bottom());
        toolbar.set_height(36.);
        if self.driver.is_some()
            && !self.asking()
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|p| toolbar.contains(p))
            })
        {
            self.take(out);
            web.act("cancel-action", "");
        }
        self.toolbar(&mut ui, toolbar, &state, &web, was_editing);
        let mut page = pane;
        page.min.y = toolbar.bottom();
        if self.taken || (self.driver.is_some() && !self.asking()) {
            let mut bar = row(pane, page.top());
            bar.set_height(28.);
            if self.driving(&ui, bar, out) {
                web.act("stop", "");
            }
            page.min.y = bar.bottom();
        }
        let emulating = web.emulation();
        let clearing = web.clearing();
        if clearing {
            web.retry_clear();
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }
        if !emulating.is_empty() || clearing {
            let mut bar = row(pane, page.top());
            bar.set_height(28.);
            if controls::emulation_bar(&ui, bar, &emulating, web.emulating_phone(), clearing) {
                let acting = web.acting();
                web.clear_emulation();
                self.cleared(acting);
            }
            page.min.y = bar.bottom();
        }
        if self.options {
            let bar = row(pane, page.top());
            page.min.y = self.options_bar(&ui, bar, &web);
        }
        if self.asking() {
            self.approval(&mut ui, page);
            #[cfg(feature = "visual")]
            if self.sample {
                // Start the embedded fixture at the actual viewport size,
                // then hide the native child before picturing the prompt.
                if start_sample {
                    web.place(ui.ctx(), page, 7.);
                }
                if self.preview.is_some() {
                    crate::visual::browser_capture(ui.ctx());
                }
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            self.web = Some(web);
            return width;
        }
        if self.profile.is_empty() && self.extensions.show(&mut ui, &mut page, &state.url, &web) {
            if std::mem::take(&mut self.extensions.open_actions) {
                self.web = Some(web);
                self.open_actions_tab();
                ui.ctx().request_repaint();
                return width;
            }
            #[cfg(feature = "visual")]
            if self.sample {
                if start_sample {
                    web.place(ui.ctx(), page, 7.);
                }
                if self.preview.is_some() {
                    crate::visual::browser_capture(ui.ctx());
                }
            }
            self.web = Some(web);
            return width;
        }
        if self.finding {
            let bar = row(pane, page.top());
            self.find_bar(&mut ui, bar, &web, &state);
            page.min.y = bar.bottom();
        }
        if !state.download.is_empty() {
            let bar = row(pane, page.top());
            label(
                &ui,
                strip(bar, 12., bar.width() - 52.),
                &state.download,
                text(&ui),
            );
            let x = strip(bar, bar.width() - 35., 30.);
            if press(&ui, x, "Dismiss download", false) {
                web.act("dismiss", "");
            }
            crate::chrome::draw(&ui, x.center(), crate::chrome::Icon::Close, dim(&ui));
            page.min.y = bar.bottom();
        }
        let status = if self.failed {
            ""
        } else if !self.note.is_empty() {
            &self.note
        } else if self.requested.is_some() && self.ssh.is_some() {
            "Forwarding the port over SSH…"
        } else if let Some(remote) = &self.remote {
            remote.status()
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
            // Keep the next table row legible above a comment card. Elements
            // needs four lines for the selection, the Console scrolls.
            dock.min.y = page.bottom()
                - if self.tab == inspect::Tab::Console {
                    130.
                } else {
                    150.
                };
            self.dock(&mut ui, dock, &state, &web);
            page.max.y = dock.top();
        }
        page = page.intersect(ui.clip_rect());
        let mut native = page;
        if self.actions && !self.failed {
            // The native toolbar measures in AppKit points, independently
            // of Cellix zoom. Agent input always starts at the page below it.
            let scale =
                ui.ctx().native_pixels_per_point().unwrap_or(1.) / ui.ctx().pixels_per_point();
            let header = 47. * scale;
            let mut bar = page;
            bar.set_height(header);
            page.min.y = bar.bottom();
            let space = state.action_left.map_or(bar.width(), |x| x * scale);
            if space > 100. {
                label(&ui, strip(bar, 12., space - 24.), "Extensions", dim(&ui));
            }
            rule(&ui, bar, line(&ui));
            // Match Chromium's integer viewport and align its bottom edge.
            native.set_width((native.width() / scale).floor() * scale);
            native.set_height((native.height() / scale).floor() * scale);
            page.max = native.max;
        }
        if page.width() >= 10. && page.height() >= 10. {
            if self.focus_comment {
                web.act("unfocus", "");
            }
            let radius = if page.bottom() == pane.bottom() { 7 } else { 0 };
            let frozen = self.composing && self.preview.is_some();
            if self.failed {
                self.error_page(&ui, page);
                #[cfg(feature = "visual")]
                if self.error_sample {
                    crate::visual::browser_capture(ui.ctx());
                }
            } else if !frozen && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) {
                web.place(ui.ctx(), native, radius as f32);
            }
            if let Some(preview) = &self.preview {
                egui::Image::new((preview.id(), page.size()))
                    .corner_radius(egui::CornerRadius {
                        sw: radius,
                        se: radius,
                        ..Default::default()
                    })
                    .paint_at(&ui, page);
                if self.composing && page.height() > 30. {
                    self.card(&mut ui, page, out);
                }
                #[cfg(feature = "visual")]
                if self.sample
                    && (!self.tools || !state.diagnostics.is_empty())
                    && (!self.finding || state.found == Some(true))
                {
                    crate::visual::browser_capture(ui.ctx());
                }
            }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(
            if state.busy || state.picking || self.requested.is_some() || self.pending.is_some() {
                50
            } else {
                500
            },
        ));
        let state = if self.driver.is_none() || self.asking() || self.taken {
            ""
        } else if self.reduce_motion {
            "still"
        } else {
            "motion"
        };
        web.act("driving", state);
        self.web = Some(web);
        width
    }
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) use super::forward::tests::check_preview_origins;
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

    pub(crate) fn check_handoff(browser: &Browser, url: &str) {
        assert!(browser.open);
        assert!(browser.driver.is_none());
        assert_eq!(browser.requested.as_deref(), Some(url));
    }

    pub(crate) fn check_tabs() {
        let mut b = Browser::default();
        b.request("https://fruit.example/one".into(), None);
        b.comment = "Add units".into();
        b.request("https://fruit.example/two".into(), None);
        assert!(
            b.comment.is_empty(),
            "the second page inherited the first page's draft"
        );
        assert_eq!(b.address, "https://fruit.example/two");
        let second = b.id;
        b.toggle();
        assert!(!b.open);
        b.toggle();
        b.select(0);
        assert_eq!(b.comment, "Add units");
        assert_eq!(b.address, "https://fruit.example/one");
        assert_ne!(b.id, second);
        let mut out = Vec::new();
        b.close_tab(0, &mut out);
        assert_eq!(b.id, second);
        assert!(out.is_empty());
        b.new_tab();
        assert!(b.id > second && b.address.is_empty());
        b.close_tab(0, &mut out);
        b.close_tab(0, &mut out);
        assert!(!b.open);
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
                ]))
                .unwrap();
            if generation == 1 {
                fake::until(&mut view, &ctx, |v, _| v.browser.open);
                assert!(view.stale() && view.browser.asking());
            }
            server
                .write_all(&fake::bytes(&[fake::frame(&fake::grid("code"), 1)]))
                .unwrap();
            fake::until(&mut view, &ctx, |v, _| !v.stale());
            // What it said of being covered (#185) is not this test's.
            let mut next = || loop {
                let cellix_wire::Incoming::Msg(bytes) = cellix_wire::read(&mut server).unwrap()
                else {
                    panic!("expected a message")
                };
                match cellix_wire::decode::<ClientMsg>(&bytes).unwrap() {
                    ClientMsg::Covered(_) => {}
                    msg => break msg,
                }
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
        let mut b=Browser {open:true, page:Page {
            picked:serde_json::from_str(r##"{"selector":"#weight","label":"Bramley 3","x":0.04,"y":0.20,"w":0.92,"h":0.08,"box":"406 × 33","font":"14px Inter","color":"black","background":"white"}"##).ok(),
            url:"http://localhost:5173/harvest".into(),
            driver:Some("Claude Code".into()),
            composing:true,
            focus_comment:true,
            ..Default::default()
        }, ..Default::default()};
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
