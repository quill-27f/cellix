//! Live browser checks run by harness/x browser. A private profile persists
//! over two invocations so that only a real, saved HttpOnly cookie can pass.
use super::{State, mac::Web};
use cellix_wire::browser::{Action, Task, Verb};
use std::ffi::{CString, c_void};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn cellix_page_test_place(tab: *mut c_void);
    fn cellix_page_test_pump();
    fn cellix_page_live() -> i32;
    fn cellix_page_test_zoom(tab: *mut c_void) -> f64;
}

fn until(web: &Web, label: &str, check: impl Fn(&State) -> bool) -> State {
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
    if expected == "ports" {
        let first = url::Url::parse(url).unwrap();
        let other = url::Url::parse(&args[3]).unwrap();
        // The first forwarded address often arrives after the native tab.
        until(web, "tab ready before the forward", |state| !state.busy);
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
    until(web, expected, |s| {
        s.title == *expected && s.diagnostics.contains("harvest") && !s.busy
    });
    for (text, found) in [("Bramley", true), ("missing text", false)] {
        web.act("find", text);
        until(web, "find", |s| s.found == Some(found));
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
    command(Verb::Fill {
        selector: "#kg".into(),
        text: "3".into(),
    });
    command(Verb::Type {
        selector: "#kg".into(),
        text: "2".into(),
    });
    command(click("#apply"));
    assert!(command(Verb::Read).contains("Packed 32 kg"));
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
    let child = until(&popup, "popup shares the signed-in profile", |s| {
        s.title == "Returning" && s.url.ends_with("/popup") && !s.busy
    });
    let text = action(&popup, &child.url, Verb::Read).unwrap();
    assert!(text.contains("opener present"), "{text}");
    let _ = action(&popup, &child.url, click("#close"));
    until(&popup, "popup closes", |s| s.closed);
    drop(popup);
    assert_eq!(web.read().title, *expected);
    println!(
        "Passed {expected} profile, find, zoom, screenshot, input, diagnostics, refusal and popup"
    );
}

pub(crate) fn check(args: &[String]) {
    let root = CString::new(args[0].as_str()).unwrap();
    let profile = if args[2] == "ports" {
        "77276fac-53e7-4aae-a8bf-80ace4baca21"
    } else {
        ""
    };
    let page = Web::test(&root, profile);
    // SAFETY: the page and the test window live through all callbacks.
    unsafe {
        cellix_page_test_place(page.handle());
    }
    run(&page, &args[1..]);
    drop(page);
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
