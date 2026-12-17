//! The store lives outside page WebContents. Nothing in a page or the agent
//! browser protocol can confirm an extension installation.
#[cfg(feature = "visual")]
pub(super) mod proof;
use super::{controls::*, mac};
use crate::store::{
    self, Candidate, Info,
    library::{self, Change},
};
use egui::{Context, Rect, RichText, Ui, UiBuilder, vec2};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn cellix_extensions_apply(
        id: *const std::ffi::c_char,
        path: *const std::ffi::c_char,
        release: *const std::ffi::c_char,
    ) -> bool;
    fn cellix_extensions_result() -> i32;
    fn cellix_extensions_cancel();
}

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    pub open_actions: bool,
    link: String,
    review: Option<String>,
    removing: Option<String>,
}

struct Download {
    id: String,
    result: Receiver<store::Result<Candidate>>,
}

#[derive(Default)]
struct Market {
    root: Option<PathBuf>,
    installed: Vec<Info>,
    updates: BTreeMap<String, Candidate>,
    queue: VecDeque<String>,
    download: Option<Download>,
    change: Option<(Change, Instant)>,
    notice: String,
    next: Option<Instant>,
}

thread_local! {
    static MARKET:RefCell<Market>=RefCell::default();
}

pub(super) fn installed() -> bool {
    MARKET.with_borrow(|market| !market.installed.is_empty())
}

pub(crate) fn tick(ctx: &Context) {
    MARKET.with_borrow_mut(|m| m.poll(ctx));
}

impl Market {
    fn poll(&mut self, ctx: &Context) {
        let now = Instant::now();
        if self.next.is_none_or(|t| t <= now) {
            let next = Duration::from_secs(86400);
            self.next = Some(now + next);
            if self.root.is_none() {
                self.root = mac::store_root();
            }
            if let Some(root) = &self.root {
                self.installed = library::installed(root);
                for info in &self.installed {
                    if !self.queue.contains(&info.id)
                        && !self.download.as_ref().is_some_and(|d| d.id == info.id)
                    {
                        self.queue.push_back(info.id.clone());
                    }
                }
            }
        }
        // The UI can repaint for other reasons before the daily timer.
        if let Some(next) = self.next {
            ctx.request_repaint_after(next.saturating_duration_since(now));
        }
        let Some(root) = &self.root else { return };
        if let Some((_, started)) = &self.change {
            // SAFETY: polled on the AppKit thread, including if the person
            // closed the workspace while the manager was open.
            let result = unsafe { cellix_extensions_result() };
            if result != 0 || started.elapsed() > Duration::from_secs(60) {
                if result == 0 {
                    // SAFETY: clear the one outstanding approved picker.
                    unsafe { cellix_extensions_cancel() }
                }
                let (change, _) = self.change.take().unwrap();
                let success = if change.remove {
                    "Extension removed"
                } else {
                    "Extension installed"
                };
                self.notice = change.finish(result == 1).err().unwrap_or(success).into();
                self.installed = library::installed(root);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
        if let Some(download) = &self.download {
            let result = match download.result.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("The download stopped. Try again."),
                Ok(r) => r,
            };
            let id = download.id.clone();
            self.download = None;
            match result {
                Ok(next) => {
                    let current = self.installed.iter().find(|i| i.id == id);
                    if current.is_some_and(|i| {
                        store::version(&i.version) >= store::version(&next.info.version)
                    }) {
                        self.notice = format!("{} is up to date", next.info.name);
                    } else {
                        self.notice.clear();
                        self.updates.insert(id, next);
                    }
                }
                Err(why) => self.notice = why.to_owned(),
            }
        }
        if let Some(id) = self.queue.pop_front() {
            let (send, result) = mpsc::channel();
            self.download = Some(Download {
                id: id.clone(),
                result,
            });
            let ctx = ctx.clone();
            let root = root.clone();
            std::thread::spawn(move || {
                let _ = send.send(store::fetch(&id, &root));
                ctx.request_repaint();
            });
        }
    }

    fn request(&mut self, id: String) {
        self.notice.clear();
        if self.root.is_none() {
            self.notice = "The local browser profile is unavailable.".into();
        } else if !self.updates.contains_key(&id)
            && !self.download.as_ref().is_some_and(|d| d.id == id)
        {
            self.queue.retain(|v| v != &id);
            self.queue.push_front(id);
        }
    }

    fn apply(&mut self, change: store::Result<Change>) {
        let change = match change {
            Ok(c) => c,
            Err(e) => {
                self.notice = e.into();
                return;
            }
        };
        let id = CString::new(change.id.as_str()).unwrap();
        let path = CString::new(change.path.as_os_str().as_encoded_bytes()).unwrap();
        let release = CString::new(change.release.as_bytes()).unwrap();
        // SAFETY: only called from a person’s confirmation click on the UI
        // thread. The manager copies both strings before returning.
        if unsafe { cellix_extensions_apply(id.as_ptr(), path.as_ptr(), release.as_ptr()) } {
            self.notice = "Waiting for Chromium…".into();
            self.change = Some((change, Instant::now()));
        } else {
            self.notice = change.finish(false).unwrap_err().into();
        }
    }
}

impl Panel {
    fn request(&mut self, m: &mut Market, id: String) {
        self.open = true;
        self.review = Some(id.clone());
        self.removing = None;
        m.request(id);
    }

    pub(super) fn show(&mut self, ui: &mut Ui, area: &mut Rect, url: &str, web: &mac::Web) -> bool {
        if !self.open {
            let Some(id) = store::item(url) else {
                return false;
            };
            let bar = row(*area, area.top());
            let button = strip(bar, bar.width() - 92., 84.);
            let installed = MARKET.with_borrow(|m| m.installed.iter().any(|i| i.id == id));
            let action = if installed { "Manage" } else { "Install" };
            label(
                ui,
                strip(bar, 12., bar.width() - 110.),
                "Chrome Web Store",
                text(ui),
            );
            let clicked = press(ui, button, action, false);
            label(ui, button.shrink2(vec2(12., 0.)), action, accent(ui));
            rule(ui, bar, line(ui));
            area.min.y = bar.bottom();
            if clicked {
                self.open = true;
                if !installed {
                    MARKET.with_borrow_mut(|m| self.request(m, id))
                }
                ui.ctx().request_repaint();
            }
            return false;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.close();
            return false;
        }
        let mut content = ui.new_child(UiBuilder::new().id_salt("extensions").max_rect(*area));
        content.set_clip_rect(content.clip_rect().intersect(*area));
        egui::ScrollArea::vertical().show(&mut content, |ui| {
            egui::Frame::NONE.inner_margin(16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(8., 10.);
                ui.spacing_mut().button_padding = vec2(10., 6.);
                MARKET.with_borrow_mut(|m| self.body(ui, m, web));
            });
        });
        true
    }

    fn close(&mut self) {
        self.open = false;
        self.link.clear();
        self.review = None;
        self.removing = None;
    }

    fn body(&mut self, ui: &mut Ui, m: &mut Market, web: &mac::Web) {
        let Some(root) = m.root.clone() else {
            ui.label("The local browser profile is unavailable.");
            return;
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Extensions")
                    .strong()
                    .size(17.)
                    .color(text(ui)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(if self.review.is_some() || self.removing.is_some() {
                        "Close"
                    } else {
                        "Done"
                    })
                    .clicked()
                {
                    self.close()
                }
            });
        });
        if m.change.is_some() {
            ui.label(&m.notice);
            return;
        }
        if let Some(id) = self.review.clone() {
            if let Some(next) = m.updates.get(&id) {
                let update = m.installed.iter().any(|i| i.id == id);
                let mut approve = false;
                let mut cancel = false;
                review(ui, &next.info, update, &mut approve, &mut cancel);
                if cancel {
                    self.review = None;
                    m.updates.remove(&id);
                } else if approve {
                    self.review = None;
                    self.link.clear();
                    let next = m.updates.remove(&id).unwrap();
                    m.apply(Change::install(&root, next));
                    ui.ctx().request_repaint();
                }
                return;
            }
            if m.queue.contains(&id) || m.download.as_ref().is_some_and(|d| d.id == id) {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Checking Web Store signatures…");
                });
                return;
            }
            self.review = None;
        }
        if let Some(id) = self.removing.clone()
            && let Some(info) = m.installed.iter().find(|i| i.id == id)
        {
            ui.label(format!("Remove {} from all local workspaces?", info.name));
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    self.removing = None
                }
                if ui.button("Remove").clicked() {
                    self.removing = None;
                    m.updates.remove(&id);
                    m.apply(Change::remove(&root, &id));
                    ui.ctx().request_repaint();
                }
            });
            return;
        }
        ui.label(RichText::new("Chrome Web Store").strong());
        ui.horizontal(|ui| {
            let text_width = ui
                .painter()
                .layout_no_wrap(
                    "Review".into(),
                    egui::TextStyle::Button.resolve(ui.style()),
                    text(ui),
                )
                .size()
                .x;
            let reserved =
                text_width + ui.spacing().button_padding.x * 2. + ui.spacing().item_spacing.x;
            let link = ui.add_sized(
                [(ui.available_width() - reserved).max(24.), 28.],
                egui::TextEdit::singleline(&mut self.link).hint_text("Paste an extension link"),
            );
            if ui.button("Review").clicked()
                || (link.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                if let Some(id) = store::item(&self.link) {
                    self.request(m, id);
                    ui.ctx().request_repaint();
                } else {
                    m.notice = "Paste a Chrome Web Store item link.".into();
                }
            }
        });
        if !m.notice.is_empty() {
            ui.label(&m.notice);
        }
        ui.separator();
        ui.label(RichText::new("Installed on this Mac").strong());
        if m.installed.is_empty() {
            ui.weak("No Web Store extensions yet.");
        }
        for info in m.installed.clone() {
            ui.push_id(&info.id, |ui| {
                ui.label(format!("{}  ·  {}", info.name, info.version));
                ui.horizontal_wrapped(|ui| {
                    let label = if m.updates.contains_key(&info.id) {
                        "Review update"
                    } else {
                        "Update"
                    };
                    if ui.button(label).clicked() {
                        self.request(m, info.id.clone());
                        ui.ctx().request_repaint();
                    }
                    if ui.button("Remove").clicked() {
                        self.removing = Some(info.id.clone())
                    }
                });
            });
        }
        ui.separator();
        if ui
            .button("Open this page with the extension toolbar")
            .clicked()
        {
            self.close();
            self.open_actions = true;
        }
        ui.weak("In the new tab, use the puzzle piece to pin extensions.");
        if ui.button("Manage in Chromium").clicked() {
            web.act("extensions", "")
        }
        ui.weak("Enable, disable or load unpacked extensions in Chromium.");
    }
}

fn review(ui: &mut Ui, info: &Info, update: bool, approve: &mut bool, cancel: &mut bool) {
    let action = if update { "Update" } else { "Install" };
    ui.label(
        RichText::new(format!("{action} {}?", info.name))
            .size(16.)
            .strong(),
    );
    ui.label(
        RichText::new(format!("Chrome Web Store  ·  Version {}", info.version)).color(dim(ui)),
    );
    ui.label(
        RichText::new(format!("Extension ID  {}", info.id))
            .small()
            .color(dim(ui)),
    );
    ui.label("Applies to all local workspaces. Only install extensions you trust.");
    ui.separator();
    ui.strong("Requested access");
    if info.permissions.is_empty() {
        ui.label("No additional permissions requested.");
    }
    for p in &info.permissions {
        let text = match p.as_str() {
            "<all_urls>" | "*://*/*" => "Read and change data on all sites",
            "activeTab" => "Access the current tab when you use the extension",
            "scripting" => "Run scripts on allowed sites",
            "storage" => "Store extension data",
            "tabs" => "Read tab titles and addresses",
            _ => p,
        };
        ui.label(format!("•  {text}"));
    }
    if !info.optional.is_empty() {
        ui.strong("Optional access");
        for p in &info.optional {
            ui.label(format!("•  {p}"));
        }
    }
    ui.separator();
    ui.horizontal(|ui| {
        *approve = ui
            .button(RichText::new(action).strong().color(accent(ui)))
            .clicked();
        *cancel = ui.button("Cancel").clicked();
    });
}

#[cfg(any(test, feature = "visual"))]
fn example() -> Info {
    Info {
        id: "abcdefghijklmnopabcdefghijklmnop".into(),
        name: "Word Counter".into(),
        version: "2.4".into(),
        permissions: ["<all_urls>", "activeTab", "scripting", "storage"]
            .map(str::to_string)
            .into(),
        optional: Default::default(),
    }
}

#[cfg(feature = "visual")]
impl Panel {
    pub(super) fn sample(&mut self, review: bool) {
        self.open = true;
        MARKET.with_borrow_mut(|m| {
            m.root = mac::store_root();
            m.next = Some(Instant::now() + Duration::from_secs(86400));
            let info = example();
            if review {
                self.review = Some(info.id.clone());
                m.updates.insert(
                    info.id.clone(),
                    Candidate {
                        info,
                        folder: tempfile::tempdir().unwrap(),
                    },
                );
            } else {
                m.installed = vec![info];
            }
        });
    }
}

#[cfg(test)]
pub(crate) fn check_review() {
    use egui::{Event, Modifiers, PointerButton, RawInput, Shape};
    let ctx = Context::default();
    crate::style::install(&ctx);
    let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(390., 610.));
    let frame = |events| {
        let (mut install, mut cancel) = (false, false);
        let mut out = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                review(ui, &example(), false, &mut install, &mut cancel);
            },
        );
        out.textures_delta.clear();
        let labels: Vec<_> = out
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect();
        (install, cancel, labels)
    };
    let (install, cancel, labels) = frame(vec![]);
    assert!(!install && !cancel);
    for phrase in [
        "Word Counter",
        "all sites",
        "current tab",
        "scripts",
        "Store extension data",
    ] {
        assert!(
            labels.iter().any(|(s, _)| s.contains(phrase)),
            "{phrase} {labels:?}"
        );
    }
    for (name, yes) in [("Cancel", false), ("Install", true)] {
        let pos = labels.iter().find(|(t, _)| t == name).unwrap().1;
        frame(vec![Event::PointerMoved(pos)]);
        let (install, cancel, _) = frame(
            [true, false]
                .into_iter()
                .map(|pressed| Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                })
                .collect(),
        );
        assert_eq!((install, cancel), (yes, !yes));
    }
}
