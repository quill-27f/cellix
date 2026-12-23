//! Live browser checks run by harness/x browser. A private profile persists
//! over two invocations so that only a real, saved HttpOnly cookie can pass.
use super::{State, mac::Web};
use cellix_wire::browser::{Action, Task, Verb};
use std::ffi::{CString, c_void};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn cellix_page_test_place(tab: *mut c_void);
    fn cellix_page_test_pump();
    fn cellix_page_test_action(tab: *mut c_void, step: *const std::ffi::c_char) -> bool;
    fn cellix_page_test_observation(start: bool) -> bool;
    fn cellix_extensions_test(path: *const std::ffi::c_char) -> bool;
    fn cellix_extensions_done() -> bool;
    fn cellix_extensions_close();
    fn cellix_page_live() -> i32;
    fn cellix_page_test_feedback(page: *mut c_void) -> bool;
    fn cellix_page_test_overlay(
        page: *mut c_void,
        png: *const std::ffi::c_char,
        output: *const std::ffi::c_char,
    ) -> bool;
    fn cellix_page_test_press(page: *mut c_void) -> bool;
    fn cellix_page_test_zoom(tab: *mut c_void) -> f64;
    fn cellix_page_test_store_button(tab: *mut c_void);
    fn cellix_page_test_reject_cookies(tab: *mut c_void);
}

pub(super) fn until(web: &Web, label: &str, mut check: impl FnMut(&State) -> bool) -> State {
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        // SAFETY: this test is running on the main AppKit thread.
        unsafe { cellix_page_test_pump() }
        let state = web.read();
        assert!(state.error.is_empty(), "{label}: {}", state.error);
        if check(&state) {
            return state;
        }
        assert!(
            Instant::now() < end,
            "wait for {label} on {} ({}, busy {})",
            state.url,
            state.title,
            state.busy
        );
    }
}

pub(super) fn toolbar(web: &Web, label: &str) {
    let name = CString::new(label).unwrap();
    // SAFETY: The fixture owns the tab, its child window and name.
    until(web, label, |_| unsafe {
        cellix_page_test_action(web.handle(), name.as_ptr())
    });
}

fn action(web: &Web, url: &str, verb: Verb) -> Result<String, String> {
    let name = verb.description();
    web.command(
        &Task {
            id: 17,
            driver: "Orchard".into(),
            action: Action { tab: None, verb },
        },
        url,
    );
    let response = until(web, name, |s| {
        assert!(s.image.is_empty(), "Agent capture leaked into evidence");
        s.answer.is_some()
    })
    .answer
    .unwrap();
    assert_eq!(response.id, 17);
    if response.error.is_empty() {
        Ok(response.output)
    } else {
        Err(response.error)
    }
}

fn run(web: &Web, args: &[String]) {
    let url = &args[0];
    let expected = &args[1];
    if expected == "inspect-retry" {
        web.act("tools", "1");
        web.act("test-missing-frame", "");
        web.load_sample();
        let state = until(
            web,
            "selecting the shipment after Chromium returned no frame",
            |s| !s.element.is_empty(),
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&state.element).unwrap()["selector"],
            "#shipment"
        );
        assert!(!state.diagnostics.is_empty());
        web.act("preview", "");
        until(web, "inspector preview", |s| {
            s.preview && !s.image.is_empty()
        });
        println!("Inspector recovered from a missing first frame");
        return;
    }
    if expected == "sentinel" {
        web.act("go", url);
        until(web, "local cookie", |s| {
            s.title == "Local profile" && !s.waiting()
        });
        return;
    }
    if expected.starts_with("private-") {
        let endpoint = url::Url::parse(url).unwrap();
        web.act(
            "ports",
            &format!(
                "{}:{}",
                endpoint.host_str().unwrap(),
                endpoint.port().unwrap()
            ),
        );
        if expected == "private-first" {
            // Make cookies finish last. Storage must not wait on their reply.
            web.act("test-cookies-last", "");
        }
        web.act("go", url);
        let returning = expected == "private-returning";
        let title = if returning { "Signed in" } else { "Sign in" };
        until(web, "private sign-in", |s| s.title == title && !s.waiting());
        let shot = action(web, url, Verb::Screenshot).unwrap();
        assert!(shot.len() > 200);
        if returning {
            use cellix_wire::profile::Request;
            web.act("test-download", "");
            web.act("go", &format!("{url}/file"));
            let mut file = vec![];
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                // SAFETY: the live fixture owns the AppKit thread.
                unsafe { cellix_page_test_pump() }
                assert!(
                    Instant::now() < deadline,
                    "no remote download: {}",
                    web.read().download
                );
                match web.transfer() {
                    Some(Request::Begin { name }) => assert_eq!(name, "apricot.txt"),
                    Some(Request::Chunk(data)) => file.extend(data),
                    Some(Request::Finish) => break,
                    Some(_) => panic!("remote download cancelled"),
                    None => continue,
                }
                web.act("download-next", "");
            }
            assert!(file == b"ripe-apricot-Z830".repeat(20000));
            web.act("download-finish", "Complete");
        }
        return;
    }
    if expected == "isolation" {
        let port = url::Url::parse(url).unwrap().port().unwrap();
        web.act("ports", &format!("127.0.0.1:{port}"));
        web.act("go", &format!("{url}extension"));
        until(web, "SSH profile ignores local extension", |s| {
            s.title == "No extension"
        });
        web.act("extensions", "");
        println!("Passed extension isolation");
        return;
    }
    if matches!(expected.as_str(), "install" | "restart" | "disable") {
        if expected != "restart" {
            let folder = CString::new(args[2].as_str()).unwrap();
            web.act("go", url);
            until(web, "local page", |s| {
                (s.title == "Fresh" || s.title == "Extension ready") && !s.waiting()
            });
            web.act("extensions", "");
            // SAFETY: the isolated live harness drives its own window on the main thread.
            unsafe {
                let selection = if expected == "install" {
                    folder.as_ptr()
                } else {
                    std::ptr::null()
                };
                until(web, "extensions manager", |_| {
                    cellix_extensions_test(selection)
                });
                until(web, expected, |_| cellix_extensions_done());
                cellix_extensions_close();
            }
        }
        web.act("go", &format!("{url}extension"));
        let title = if expected == "disable" {
            "No extension"
        } else {
            "Extension ready"
        };
        until(web, "content script and worker", |s| {
            s.url.ends_with("/extension") && s.title == title && !s.waiting()
        });
        if expected != "disable" {
            let step = |label: &str| toolbar(web, label);
            step("pinned");
            if expected == "install" {
                for label in [
                    "menu", "unpin", "unpinned", "pin", "pinned", "menu", "leave", "return",
                ] {
                    step(label);
                }
            }
            step("click");
            until(web, "action handler and badge", |state| {
                state.title == "Clicked 42"
            });
        }
        println!("Passed extension {expected}");
        return;
    }
    if expected == "ports" {
        let first = url::Url::parse(url).unwrap();
        let other = url::Url::parse(&args[3]).unwrap();
        // The first forwarded address often arrives after the native tab.
        until(web, "tab ready before the forward", |state| {
            !state.waiting()
        });
        web.act(
            "ports",
            &format!(
                "127.0.0.1:{},127.0.0.1:{}",
                first.port().unwrap(),
                other.port().unwrap()
            ),
        );
        web.act("go", url);
        until(web, "forwarded API", |state| {
            if !state.resource.is_empty() {
                assert_eq!(state.resource, args[2]);
                web.act("resource", &args[3]);
            }
            state.title == "Forwarded"
        });
        return;
    }
    web.act("tools", "1");
    web.act("go", url);
    let mut icon = false;
    until(web, expected, |s| {
        icon |= s.icon.as_ref().is_some_and(|png| png.starts_with("iVBOR"));
        icon && s.title == *expected && s.diagnostics.contains("harvest") && !s.waiting()
    });
    for (text, found) in [("Bramley", true), ("missing text", false)] {
        web.act("find", text);
        let result = until(web, "find", |s| s.found == Some(found));
        assert_eq!(result.matches, u32::from(found));
        if found {
            web.act("next", text);
            let result = until(web, "next", |s| s.found == Some(true));
            assert_eq!(result.ordinal, 1);
        }
    }
    for percent in [140, 100] {
        web.act("zoom", &percent.to_string());
        // SAFETY: the tab is owned by this test on the main thread.
        until(web, "zoom", |_| {
            (unsafe { cellix_page_test_zoom(web.handle()) } - percent as f64 / 100.).abs() < 0.001
        });
        web.act("capture", "");
        until(web, "screenshot", |s| s.image.starts_with("iVBOR"));
    }
    web.act("tools", "0");
    let command = |v| action(web, url, v).unwrap();
    let tree = command(Verb::Tree);
    for (role, name, selector) in [
        ("heading", "Bramley", None),
        ("textbox", "Weight", Some("#kg")),
        ("button", "Apply", Some("#apply")),
    ] {
        assert!(tree.contains(&format!("{role} \"{name}\"")), "{tree}");
        if let Some(selector) = selector {
            let reply = command(Verb::Find {
                text: name.to_lowercase(),
            });
            assert!(reply.contains(selector), "{reply}");
        }
    }
    assert!(!tree.contains("unreadable"));
    assert!(!command(Verb::Read).contains("unreadable"));
    assert!(action(web, "https://changed.example/", Verb::Read).is_err());
    let click = |s: &str| Verb::Click { selector: s.into() };
    for blocked in [
        Verb::Type {
            selector: "#secret".into(),
            text: "x".into(),
        },
        click("#logout"),
        Verb::Screenshot,
    ] {
        assert!(action(web, url, blocked).is_err());
    }
    web.act("driving", "motion");
    command(Verb::Fill {
        selector: "#kg".into(),
        text: "3".into(),
    });
    command(Verb::Type {
        selector: "#kg".into(),
        text: "2".into(),
    });
    // SAFETY: this test is running on the main AppKit thread.
    assert!(
        unsafe { cellix_page_test_feedback(web.handle()) },
        "the cursor must point into the actual highlighted field after typing"
    );
    command(click("#apply"));
    assert!(command(Verb::Read).contains("Packed 32 kg"));
    if let Some(output) = std::env::var_os("CELLIX_CURSOR_CAPTURE") {
        let path = CString::new(output.as_encoded_bytes()).unwrap();
        command(Verb::Fill {
            selector: "#kg".into(),
            text: "32".into(),
        });
        let image = CString::new(command(Verb::Screenshot)).unwrap();
        // SAFETY: the two owned strings live through the synchronous
        // capture on this disposable browser's main thread.
        assert!(unsafe { cellix_page_test_overlay(web.handle(), image.as_ptr(), path.as_ptr()) });
    }
    command(Verb::Scroll { pixels: 150 });
    until(web, "scroll by 150", |_| {
        command(Verb::Read).contains("Scrolled to 150")
    });
    assert!(command(Verb::Screenshot).starts_with("iVBOR"));
    assert!(command(Verb::Console).contains("harvest"));
    let network = command(Verb::Network);
    assert!(
        network.contains("/fruit") && !network.contains("private-query"),
        "{network}"
    );
    assert!(command(Verb::Read).contains("test cookie sent"));
    command(click("#open"));
    until(web, "popup", |s| s.popup);
    let popup = web.popup().unwrap();
    assert!(web.popup().is_none());
    // Desktop selects the new tab before delivering input. Give its
    // renderer the same visible viewport in the fixture.
    // SAFETY: this test owns the popup and runs on the AppKit thread.
    unsafe { cellix_page_test_place(popup.handle()) };
    let child = until(&popup, "popup shares the signed-in profile", |s| {
        s.title == "Returning" && s.url.ends_with("/popup") && !s.waiting()
    });
    let text = action(&popup, &child.url, Verb::Read).unwrap();
    assert!(text.contains("opener present"), "{text}");
    let _ = action(&popup, &child.url, click("#close"));
    until(&popup, "popup closes", |s| s.closed);
    drop(popup);
    assert_eq!(web.read().title, *expected);
    web.act("go", &format!("{url}#harvest"));
    until(web, "history entry", |s| {
        s.url.ends_with("#harvest") && s.back
    });
    web.act("back", "");
    until(web, "history back", |s| s.url == *url && s.forward);
    web.act("forward", "");
    let entry = until(web, "history forward", |s| {
        s.url.ends_with("#harvest") && s.back
    });
    web.act("hard-reload", "");
    until(web, "hard reload", |s| {
        s.generation != entry.generation && !s.waiting() && s.title == "Returning"
    });
    web.act("back", "");
    until(web, "original history entry", |s| {
        s.url == *url && !s.waiting()
    });
    use cellix_wire::browser::computer::Input;
    web.command(
        &Task {
            id: 18,
            driver: "Orchard".into(),
            action: Action {
                tab: None,
                verb: Verb::Computer {
                    input: Input::Wait { millis: 2000 },
                },
            },
        },
        url,
    );
    // SAFETY: send a real AppKit event into this fixture's own window.
    assert!(
        unsafe { cellix_page_test_press(web.handle()) },
        "the person's click must cancel automation before the page receives it"
    );
    let mut paused = false;
    let mut cancelled = false;
    until(web, "person takes over", |s| {
        paused |= s.human;
        cancelled |= s
            .answer
            .as_ref()
            .is_some_and(|a| a.id == 18 && a.error.contains("cancelled"));
        paused && cancelled
    });
    println!(
        "Passed {expected} profile, find, zoom, screenshot, input, diagnostics, refusal and popup"
    );
}

fn close_private(page: Web, url: &str, slow: bool) {
    use cellix_wire::profile::{Reply, Request};
    use std::rc::Rc;
    let ctx = egui::Context::default();
    let mut browser = super::Browser::default();
    browser.use_remote_profile("live-fixture");
    browser.load_profile(12).unwrap();
    browser.profile_reply(Reply::Loaded {
        revision: [0; 32],
        state: vec![],
    });
    if slow {
        page.act("test-hold-final", "yes");
    }
    browser.web = Some(Rc::new(page));
    let weak = Rc::downgrade(browser.web.as_ref().unwrap());
    // Drop the UI tab. The only remaining owner must be the save queue.
    browser.close_tab(0, &mut vec![]);
    assert!(browser.web.is_none() && weak.strong_count() == 1);
    let start = Instant::now();
    loop {
        // SAFETY: pump AppKit on the fixture thread as a normal frame would.
        unsafe { cellix_page_test_pump() }
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "missing final write"
        );
        if slow && start.elapsed() >= Duration::from_millis(550) {
            weak.upgrade().unwrap().act("test-hold-final", "");
        }
        let Some(Request::Save { state, .. }) = browser.sync_profile(&ctx) else {
            continue;
        };
        assert!(!slow || start.elapsed() >= Duration::from_millis(550));
        assert_eq!(weak.strong_count(), 1);
        let mut snapshot: serde_json::Value = serde_json::from_slice(&state).unwrap();
        let origin = cellix_wire::browser::site(url).unwrap();
        let data = snapshot["storage"][origin].take();
        let cookies = super::mac::Sample {
            cookies: serde_json::from_value(snapshot["cookies"].take()).unwrap(),
            storage: (!data.is_null()).then(|| super::mac::Record {
                url: url.into(),
                data,
            }),
        };
        browser.profile_reply(Reply::Saved { revision: [1; 32] });
        assert!(weak.upgrade().is_none() && !browser.saving_profile());
        assert!(
            cookies
                .cookies
                .iter()
                .any(|cookie| cookie["name"] == "session"
                    && cookie["httpOnly"] == true
                    && cookie["session"] == true)
        );
        // A pipe to the fixture owns the remote end. No test snapshot or
        // cookie file ever lands in the browser's data directory.
        assert!(
            cookies.storage.is_some(),
            "private site storage not captured"
        );
        println!("{}", serde_json::to_string(&cookies).unwrap());
        break;
    }
}

pub(crate) fn check(args: &[String]) {
    // The window's first moment, for a fixture that promises how long it stays.
    let shown = Instant::now();
    let root = CString::new(args[0].as_str()).unwrap();
    let profile =
        if args[2].starts_with("private-") || matches!(args[2].as_str(), "ports" | "isolation") {
            "77276fac-53e7-4aae-a8bf-80ace4baca21"
        } else {
            ""
        };
    let observed = args[2].starts_with("private-");
    // SAFETY: this is the AppKit thread and both calls bracket the first
    // Chromium initialization in a fresh test application.
    if observed {
        assert!(unsafe { cellix_page_test_observation(true) });
    }
    let page = Web::test(&root, profile);
    if observed {
        // SAFETY: balances the observer registered above.
        assert!(unsafe { cellix_page_test_observation(false) });
    }
    if args[2] == "private-returning" {
        let data = std::io::read_to_string(std::io::stdin()).unwrap();
        page.act("restore", &data);
        let sample: super::mac::Sample = serde_json::from_str(&data).expect("fixture snapshot");
        page.seed(&args[1], &sample.storage.unwrap().data);
    }
    if matches!(
        args[2].as_str(),
        "install" | "restart" | "disable" | "isolation" | "store" | "store-button"
    ) || args.get(3).is_some_and(|s| s == "action-toolbar")
    {
        page.act("action-toolbar", "");
    }
    // SAFETY: the page and the test window live through all callbacks.
    unsafe {
        cellix_page_test_place(page.handle());
    }
    if args[2] == "store-button" {
        store_button(page, std::path::Path::new(&args[0]), &args[1], shown);
        super::shutdown();
        return;
    }
    if args[2] == "store" {
        super::market::proof::run(
            &page,
            &args[1],
            &std::path::Path::new(&args[0]).join("Cellix Extensions"),
            args.get(3).is_some_and(|s| s == "--actions"),
        );
        // SAFETY: close the test manager on the AppKit thread.
        unsafe {
            cellix_extensions_close();
        }
    } else {
        run(&page, &args[1..]);
    }
    if observed {
        close_private(page, &args[1], args[2] == "private-first");
    } else {
        drop(page);
    }
    // A profile must not depend on the shutdown fallback to free its views.
    let deadline = Instant::now() + Duration::from_secs(2);
    // SAFETY: pump the same AppKit thread until the last close callback.
    unsafe {
        while cellix_page_live() != 0 {
            assert!(Instant::now() < deadline, "Chromium kept a tab after close");
            cellix_page_test_pump();
        }
    }
    super::shutdown();
}

/// #181: the Store page's own "Add to Chrome", pressed with a user gesture in a temporary
/// profile. Prints what happened and exits nonzero if Chromium put the extension in the profile
/// by its own installer, or left a package on disk, or didn't hand Cellix the id.
fn store_button(page: Web, profile: &std::path::Path, local: &str, shown: Instant) {
    const LINK: &str =
        "https://chromewebstore.google.com/detail/word-counter/cbjddaobmdfhbfgdgjocbhklpmclcboe";
    const ID: &str = "cbjddaobmdfhbfgdgjocbhklpmclcboe";
    let started = Instant::now();
    // A page of the script's own on 127.0.0.1 with the same button, to prove the script before the
    // real Store: its button navigates to a package URL the way the Store's installer fetches one.
    let target = if local.contains("/detail/") {
        local
    } else {
        LINK
    };
    page.act("go", target);
    let mut pressed = Instant::now() - Duration::from_secs(5);
    // The window shows for 20 s at most, whatever has happened, and closes the moment the id is
    // heard. The profile is looked at after it has closed.
    let end = shown + Duration::from_secs(20);
    let mut heard = None;
    let mut message = String::new();
    while Instant::now() < end {
        // SAFETY: this fixture runs on the main AppKit thread.
        unsafe { cellix_page_test_pump() }
        let state = page.read();
        if state.url.starts_with("https://consent.google.com/") {
            unsafe { cellix_page_test_reject_cookies(page.handle()) }
        }
        if !state.download.is_empty() {
            message = state.download.clone();
        }
        if !state.install.is_empty() {
            heard = Some((state.install.clone(), started.elapsed()));
            break;
        }
        if !state.busy
            && state.url.contains("/detail/")
            && pressed.elapsed() > Duration::from_secs(2)
        {
            pressed = Instant::now();
            println!(
                "store-button: pressing on {} ({:?})",
                state.url, state.title
            );
            unsafe { cellix_page_test_store_button(page.handle()) }
        }
    }
    let open_for = shown.elapsed();
    drop(page);
    let closing = Instant::now() + Duration::from_secs(2);
    // SAFETY: pump the same AppKit thread until the last close callback.
    unsafe {
        while cellix_page_live() != 0 && Instant::now() < closing {
            cellix_page_test_pump();
        }
    }
    // Chromium's own installer, if it ran, finishes within moments of the download, in the
    // browser process, which lives on without the window.
    let looked = Instant::now();
    let settle = looked + Duration::from_secs(10);
    while Instant::now() < settle {
        unsafe { cellix_page_test_pump() }
    }
    println!(
        "store-button: window open {:.1} s, then the profile looked at for {:.1} s",
        open_for.as_secs_f32(),
        looked.elapsed().as_secs_f32()
    );
    let mut found = Vec::new();
    let mut stack = vec![(profile.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ID || name.ends_with(".crx") {
                found.push(path.clone());
            }
            if depth < 6 && e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push((path, depth + 1));
            }
        }
    }
    println!(
        "store-button: id heard {:?}; bar says {:?}; extension or package in the profile: {:?}",
        heard, message, found
    );
    assert!(
        heard.as_ref().is_some_and(|(id, _)| id == ID),
        "the button's id never reached Cellix"
    );
    assert!(
        found.is_empty(),
        "Chromium installed or kept the package itself: {found:?}"
    );
}
