//! Opt-in live proof using a disposable visual profile. All consent clicks
//! land on the rendered controls, including the final Chromium confirmation.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};
use std::ffi::c_void;

const LINK: &str =
    "https://chromewebstore.google.com/detail/word-counter/cbjddaobmdfhbfgdgjocbhklpmclcboe";

unsafe extern "C" {
    fn cellix_page_test_pump();
    fn cellix_page_test_reject_cookies(page: *mut c_void);
    fn cellix_page_test_extension(page: *mut c_void, start: bool) -> bool;
    fn cellix_extensions_confirm_removal() -> bool;
}

struct Proof<'a> {
    ctx: Context,
    web: &'a mac::Web,
    market: Market,
    panel: Panel,
    url: String,
}

impl Proof<'_> {
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        // SAFETY: this fixture and the live browser share the main AppKit thread.
        unsafe { cellix_page_test_pump() }
        self.market.poll(&self.ctx);
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(460., 765.));
        let mut output = self.ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            },
            |ui| {
                // Exchange the isolated manager with the thread-local one just
                // while painting. No callbacks cross into another workspace.
                MARKET.with_borrow_mut(|m| std::mem::swap(m, &mut self.market));
                let mut area = screen;
                self.panel.show(ui, &mut area, &self.url, self.web);
                MARKET.with_borrow_mut(|m| std::mem::swap(m, &mut self.market));
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(t) => Some((
                    t.galley.text().to_owned(),
                    t.pos + t.galley.rect.center().to_vec2(),
                )),
                _ => None,
            })
            .collect()
    }

    fn click(&mut self, label: &str) {
        let start = Instant::now();
        let pos = loop {
            let labels = self.frame(vec![]);
            if let Some((_, pos)) = labels.iter().find(|(t, _)| t == label) {
                break *pos;
            }
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "missing {label} on {labels:?}"
            );
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            }]);
        }
    }

    fn settle(&mut self, remove: bool) {
        let start = Instant::now();
        assert!(self.market.change.is_some(), "{}", self.market.notice);
        let mut pressed = false;
        while self.market.change.is_some() {
            if remove && !pressed && start.elapsed() >= Duration::from_millis(650) {
                // SAFETY: only the child confirmation from the fixture's own
                // Chromium manager, scoped to the test extension by ID.
                pressed |= unsafe { cellix_extensions_confirm_removal() };
            }
            self.frame(vec![]);
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "No answer from Chromium (remove={remove}, pressed confirmation={pressed})"
            );
        }
        assert_eq!(
            self.market.installed.is_empty(),
            remove,
            "{}",
            self.market.notice
        );
    }

    fn remove(&mut self) {
        self.click("Remove");
        self.click("Remove");
        self.settle(true);
        println!("Removed in Chromium and from disk");
    }
}

pub(in crate::browser) fn run(
    page: &mac::Web,
    preview: &str,
    root: &std::path::Path,
    actions: bool,
) {
    let ctx = Context::default();
    crate::style::install(&ctx);
    let id = store::item(LINK).unwrap();
    let mut proof = Proof {
        ctx,
        web: page,
        market: Market {
            root: Some(root.to_owned()),
            next: Some(Instant::now() + Duration::from_secs(86400)),
            ..Default::default()
        },
        panel: Panel::default(),
        url: String::new(),
    };
    page.act("go", LINK);
    let state = super::super::fixture::until(page, "Chrome Web Store page", |s| {
        // Never accept optional cookies on the live Store test.
        if s.url.starts_with("https://consent.google.com/") {
            // SAFETY: this test owns the browser on the main AppKit thread.
            unsafe { cellix_page_test_reject_cookies(page.handle()) }
        }
        !s.busy && store::item(&s.url).as_ref() == Some(&id)
    });
    proof.url = state.url;
    proof.click("Install");
    proof.click("Install");
    proof.settle(false);
    println!("Installed via store page");
    // SAFETY: the Web owns its native tab throughout this test.
    unsafe {
        cellix_page_test_extension(page.handle(), true);
    }
    page.act("go", preview);
    super::super::fixture::until(page, "content script", |s| {
        s.title == "Loaded" && unsafe { cellix_page_test_extension(page.handle(), false) }
    });
    println!("Content script ran on loopback");
    let step = |label: &str| super::super::fixture::toolbar(page, label);
    step("pinned");
    step("menu");
    step("word-counter");
    step("menu");
    if actions {
        step("activate");
        step("active");
        step("toolbar-picture");
        step("click");
        step("popup");
        step("popup-picture");
        step("escape");
        step("dismissed");
        step("click");
        step("popup");
        step("outside");
        step("dismissed");
        println!("Word Counter opened from the toolbar and dismissed by Escape and outside click");
    }
    proof.url = preview.into();
    proof.remove();
    proof.click("Paste an extension link");
    proof.frame(vec![Event::Paste(LINK.into())]);
    assert_eq!(proof.panel.link, LINK);
    proof.click("Review");
    proof.click("Install");
    proof.settle(false);
    println!("Installed via pasted link");

    // Use a controlled unpacked predecessor with the verified key and
    // no scripts. Its replacement must come from the real signed package.
    let mut info = proof.market.installed[0].clone();
    let release = info.version.clone();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join(&id).join("manifest.json")).unwrap())
            .unwrap();
    proof.remove();
    let folder = tempfile::tempdir_in(root).unwrap();
    let old = serde_json::json!({"key":manifest["key"],"name":"Test predecessor","version":"0.1","manifest_version":3});
    std::fs::write(folder.path().join("manifest.json"), old.to_string()).unwrap();
    info.version = "0.1".into();
    proof
        .market
        .apply(Change::install(root, Candidate { info, folder }));
    proof.settle(false);
    // A daily scan discovers the available update. It must not replace
    // this installation until the person approves the reviewed permissions.
    proof.market.next = Some(Instant::now());
    proof.click("Review update");
    assert_eq!(proof.market.installed[0].version, "0.1");
    proof.click("Update");
    proof.settle(false);
    assert_eq!(proof.market.installed[0].version, release);
    println!("Updated from fixture 0.1 to signed {release}");
    proof.remove();
}
