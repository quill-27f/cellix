//! Drive the same command boundary both Chromium transports use.
use super::*;
use cellix_wire::browser::computer::{Capture, Emulation};

#[derive(Default)]
struct Tab {
    console: Console,
    loader: u32,
    private: bool,
    takeover: bool,
    events: Vec<Value>,
    clips: Vec<Value>,
    media: Emulated,
    sessions: u32,
    /// A method the browser refuses.
    refuse: Option<&'static str>,
    calls: Vec<(String, Value)>,
    shots: Vec<Value>,
    /// A method the browser refuses once, then accepts.
    refuse_once: Option<&'static str>,
    /// What the live DevTools session holds right now: the last value of each override that
    /// is not back to the browser's own.
    live: std::collections::BTreeMap<&'static str, Value>,
}

impl Transport for Tab {
    fn request(&mut self, method: &'static str, params: Value) -> Result<Value, String> {
        Ok(match method {
            "Page.getFrameTree" => {
                json!({"frameTree":{"frame":{"id":"root","url":"https://example.org/a","loaderId":self.loader.to_string()}}})
            }
            "Page.createIsolatedWorld" => json!({"executionContextId":123}),
            "Runtime.evaluate" => {
                assert_eq!(params["contextId"], 123);
                let value = match params["expression"].as_str().unwrap() {
                    "[location.href,document.readyState,performance.timeOrigin]" => {
                        json!(["https://example.org/a", "complete", 45])
                    }
                    "[innerWidth,innerHeight,devicePixelRatio,scrollX,scrollY]" => {
                        json!([900, 600, 2, 5, 170])
                    }
                    _ if self.private => json!({"error":"private"}),
                    e if e.contains("\"measure\":true") => json!({"box":[10.0,20.0,110.0,70.0]}),
                    _ => json!({"x":44,"y":56}),
                };
                json!({"result":{"value":value}})
            }
            "Input.dispatchMouseEvent" | "Input.dispatchKeyEvent" | "Input.insertText" => {
                self.events.push(params);
                json!({})
            }
            m if self.refuse == Some(m) => return Err(format!("{m} refused")),
            m if self.refuse_once == Some(m) => {
                self.refuse_once = None;
                return Err(format!("{m} refused"));
            }
            m if m.starts_with("Emulation.") || m.starts_with("Network.") => {
                self.calls.push((m.into(), params.clone()));
                let off = match m {
                    "Emulation.clearDeviceMetricsOverride" => {
                        self.live.remove("viewport");
                        true
                    }
                    "Emulation.setTouchEmulationEnabled"
                    | "Emulation.setEmitTouchEventsForMouse" => params["enabled"] == false,
                    "Emulation.setTimezoneOverride" => params["timezoneId"] == "",
                    "Emulation.setLocaleOverride" => params["locale"] == "",
                    "Emulation.setGeolocationOverride" => params == json!({}),
                    "Emulation.setCPUThrottlingRate" => params["rate"] == 1,
                    "Network.emulateNetworkConditions" => {
                        params["offline"] == false && params["latency"] == 0
                    }
                    "Emulation.setEmulatedMedia" => params == Emulated::default().media(),
                    _ => false,
                };
                let key = match m {
                    "Emulation.setDeviceMetricsOverride" => "viewport",
                    "Emulation.setTouchEmulationEnabled" => "touch",
                    "Emulation.setEmitTouchEventsForMouse" => "mouse-touch",
                    "Emulation.setTimezoneOverride" => "timezone",
                    "Emulation.setLocaleOverride" => "locale",
                    "Emulation.setGeolocationOverride" => "geo",
                    "Emulation.setCPUThrottlingRate" => "cpu",
                    "Network.emulateNetworkConditions" => "network",
                    "Emulation.setEmulatedMedia" => "media",
                    _ => "",
                };
                if !key.is_empty() {
                    if off {
                        self.live.remove(key);
                    } else {
                        self.live.insert(key, params);
                    }
                }
                json!({})
            }
            "Page.getLayoutMetrics" => {
                json!({"cssContentSize":{"width":900.0,"height":3000.0}})
            }
            "Page.captureScreenshot" => {
                self.shots.push(params.clone());
                self.clips.push(params["clip"].clone());
                json!({"data":"png"})
            }
            _ => panic!("unexpected action {method}"),
        })
    }

    fn console(&mut self) -> &mut Console {
        &mut self.console
    }
    fn emulated(&mut self) -> &mut Emulated {
        &mut self.media
    }
    fn cancelled(&self) -> bool {
        self.takeover
    }
}

#[test]
fn computer_input_uses_trusted_events_only_in_the_approved_document() {
    let tab = &mut Tab::default();
    let doc = current(tab, "a").unwrap().document;
    let click = || Verb::Computer {
        input: Input::Click {
            at: [12, 37],
            button: Button::Right,
            count: 2,
            modifiers: 8,
        },
    };
    assert!(act(tab, "b", click(), &doc).is_err());
    tab.loader += 1;
    assert!(act(tab, "a", click(), &doc).is_err());
    let doc = current(tab, "a").unwrap().document;
    tab.private = true;
    for action in [
        click(),
        Verb::Screenshot,
        Verb::Computer {
            input: Input::Type {
                text: "test".into(),
            },
        },
    ] {
        assert_eq!(act(tab, "a", action, &doc).unwrap_err(), "private");
    }
    tab.private = false;
    tab.takeover = true;
    assert!(act(tab, "a", click(), &doc).is_err());
    tab.takeover = false;
    assert!(tab.events.is_empty() && tab.clips.is_empty());
    act(tab, "a", click(), &doc).unwrap();
    let mut events = tab.events.iter();
    assert_eq!(events.next().unwrap()["type"], "mouseMoved");
    for count in 1..=2 {
        for (kind, buttons) in [("mousePressed", 2), ("mouseReleased", 0)] {
            let event = events.next().unwrap();
            assert_eq!(event["type"], kind);
            assert_eq!(event["button"], "right");
            assert_eq!(event["buttons"], buttons);
            assert_eq!(event["clickCount"], count);
            assert_eq!(event["modifiers"], 8);
            assert_eq!(event["x"], 12);
            assert_eq!(event["y"], 37);
        }
    }
    assert!(events.next().is_none());
    act(
        tab,
        "a",
        Verb::Computer {
            input: Input::Key {
                chord: "Return".into(),
            },
        },
        &doc,
    )
    .unwrap();
    assert_eq!(tab.events[5]["type"], "keyDown");
    assert_eq!(tab.events[5]["text"], "\r");
    assert_eq!(tab.events[6]["type"], "keyUp");
}

#[test]
fn a_zoom_crop_uses_viewport_css_pixels_after_scrolling() {
    let tab = &mut Tab::default();
    let doc = current(tab, "a").unwrap().document;
    let crop = |to| Verb::Computer {
        input: Input::Zoom { from: [10, 20], to },
    };
    assert!(act(tab, "a", crop([1000, 100]), &doc).is_err());
    act(tab, "a", crop([80, 100]), &doc).unwrap();
    act(tab, "a", Verb::Screenshot, &doc).unwrap();
    assert_eq!(tab.clips.len(), 2);
    assert_eq!(
        tab.clips[0],
        json!({"x":15.0,"y":190.0,"width":70,"height":80,"scale":1.0})
    );
    assert_eq!(
        tab.clips[1],
        json!({"x":5.0,"y":170.0,"width":900,"height":600,"scale":0.5})
    );
}

fn computer(tab: &mut Tab, input: Input) -> Result<String, String> {
    tab.sessions += 1;
    let doc = current(tab, "a").unwrap().document;
    act(tab, "a", Verb::Computer { input }, &doc)
}

#[test]
fn a_viewport_is_emulated_with_touch_and_the_screenshot_follows_it() {
    let tab = &mut Tab::default();
    computer(
        tab,
        Input::Emulate {
            emulation: Emulation::Viewport {
                width: 390,
                height: 844,
                dpr: 300,
                mobile: true,
                touch: true,
            },
        },
    )
    .unwrap();
    assert_eq!(tab.calls[0].0, "Emulation.setDeviceMetricsOverride");
    assert_eq!(
        tab.calls[0].1,
        json!({"width":390,"height":844,"deviceScaleFactor":3.0,"mobile":true,
            "screenWidth":390,"screenHeight":844})
    );
    assert_eq!(tab.calls[1].0, "Emulation.setTouchEmulationEnabled");
    // Chromium reads the page's viewport meta tag only in the mobile configuration: without
    // it a 390 px phone lays a 600 px page out at 600 and shows no overflow at all.
    assert_eq!(
        tab.calls[1].1,
        json!({"enabled":true,"maxTouchPoints":5,"configuration":"mobile"})
    );
    assert_eq!(tab.calls[2].0, "Emulation.setEmitTouchEventsForMouse");
    assert_eq!(tab.calls[2].1["enabled"], true);
    assert_eq!(tab.calls[2].1["configuration"], "mobile");
    // Mobile without touch asked for is still a phone, with a touch screen.
    tab.calls.clear();
    computer(
        tab,
        Input::Emulate {
            emulation: Emulation::Viewport {
                width: 390,
                height: 844,
                dpr: 300,
                mobile: true,
                touch: false,
            },
        },
    )
    .unwrap();
    assert_eq!(tab.calls[1].1["enabled"], true);
    // A desktop size is not a phone.
    tab.calls.clear();
    computer(
        tab,
        Input::Emulate {
            emulation: Emulation::Viewport {
                width: 1280,
                height: 800,
                dpr: 100,
                mobile: false,
                touch: false,
            },
        },
    )
    .unwrap();
    assert_eq!(
        tab.calls[1].1,
        json!({"enabled":false,"maxTouchPoints":1,"configuration":"desktop"})
    );
}

#[test]
fn media_settings_add_up_instead_of_replacing_each_other() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    computer(tab, set(Emulation::ColorScheme { dark: true })).unwrap();
    computer(tab, set(Emulation::ReducedMotion { on: true })).unwrap();
    computer(tab, set(Emulation::Print { on: true })).unwrap();
    let (method, params) = tab.calls.last().unwrap();
    assert_eq!(method, "Emulation.setEmulatedMedia");
    assert_eq!(params["media"], "print");
    let features = params["features"].as_array().unwrap();
    for (name, value) in [
        ("prefers-color-scheme", "dark"),
        ("prefers-reduced-motion", "reduce"),
    ] {
        assert!(
            features
                .iter()
                .any(|f| f["name"] == name && f["value"] == value),
            "{name} lost: {features:?}"
        );
    }
    computer(tab, set(Emulation::Reset)).unwrap();
    let (_, params) = tab
        .calls
        .iter()
        .rev()
        .find(|c| c.0 == "Emulation.setEmulatedMedia")
        .unwrap();
    assert_eq!(params["media"], "");
    assert_eq!(params["features"], json!([]));
    let methods: Vec<_> = tab.calls.iter().map(|c| c.0.as_str()).collect();
    for cleared in [
        "Emulation.clearDeviceMetricsOverride",
        "Emulation.setCPUThrottlingRate",
        "Network.emulateNetworkConditions",
        "Emulation.setGeolocationOverride",
        "Emulation.setTimezoneOverride",
        "Emulation.setLocaleOverride",
    ] {
        assert!(methods.contains(&cleared), "reset skipped {cleared}");
    }
}

#[test]
fn throttling_location_and_language_reach_the_page() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    computer(tab, set(Emulation::Cpu { rate: 4 })).unwrap();
    computer(
        tab,
        set(Emulation::Network {
            offline: false,
            latency: 150,
            down: 50_000,
            up: 20_000,
        }),
    )
    .unwrap();
    computer(
        tab,
        set(Emulation::Geo {
            lat: 52_500_000,
            lon: 13_400_000,
        }),
    )
    .unwrap();
    computer(
        tab,
        set(Emulation::Timezone {
            id: "Europe/Berlin".into(),
        }),
    )
    .unwrap();
    computer(
        tab,
        set(Emulation::Locale {
            tag: "de-DE".into(),
        }),
    )
    .unwrap();
    let last = |name: &str| {
        tab.calls
            .iter()
            .rev()
            .find(|c| c.0 == name)
            .unwrap_or_else(|| panic!("{name} never sent"))
            .1
            .clone()
    };
    assert_eq!(last("Emulation.setCPUThrottlingRate"), json!({"rate":4}));
    assert_eq!(
        last("Network.emulateNetworkConditions"),
        json!({"offline":false,"latency":150,"downloadThroughput":50000,"uploadThroughput":20000})
    );
    assert_eq!(last("Emulation.setGeolocationOverride")["latitude"], 52.5);
    assert_eq!(
        last("Emulation.setTimezoneOverride"),
        json!({"timezoneId":"Europe/Berlin"})
    );
    assert_eq!(
        last("Emulation.setLocaleOverride"),
        json!({"locale":"de-DE"})
    );
    assert!(
        computer(tab, set(Emulation::Cpu { rate: 0 })).is_err(),
        "a rate below 1 is refused"
    );
    assert!(computer(tab, set(Emulation::Timezone { id: "a b;".into() })).is_err());
}

#[test]
fn a_full_page_capture_covers_the_content_and_stays_within_the_cap() {
    let tab = &mut Tab::default();
    computer(
        tab,
        Input::Capture {
            capture: Capture::Full,
        },
    )
    .unwrap();
    assert_eq!(
        tab.shots[0]["clip"],
        json!({"x":0.0,"y":0.0,"width":900.0,"height":3000.0,"scale":0.5})
    );
    assert_eq!(tab.shots[0]["captureBeyondViewport"], true);
}

#[test]
fn an_element_capture_clips_to_the_element_in_page_coordinates() {
    let tab = &mut Tab::default();
    computer(
        tab,
        Input::Capture {
            capture: Capture::Element {
                selector: "main".into(),
            },
        },
    )
    .unwrap();
    assert_eq!(
        tab.shots[0]["clip"],
        json!({"x":10.0,"y":20.0,"width":100.0,"height":50.0,"scale":0.5})
    );
    tab.private = true;
    let err = computer(
        tab,
        Input::Capture {
            capture: Capture::Element {
                selector: "input".into(),
            },
        },
    );
    assert_eq!(err.unwrap_err(), "private");
}

fn marked(tab: &mut Tab, input: Input) -> Result<String, String> {
    tab.calls.push(("session".into(), json!(tab.sessions + 1)));
    computer(tab, input)
}

#[test]
fn emulation_belongs_to_the_tab_and_returns_at_the_start_of_every_session() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    marked(
        tab,
        set(Emulation::Viewport {
            width: 390,
            height: 844,
            dpr: 300,
            mobile: true,
            touch: true,
        }),
    )
    .unwrap();
    marked(tab, set(Emulation::ColorScheme { dark: true })).unwrap();
    tab.calls.clear();
    // Separate actions, each a new session with none of DevTools' overrides.
    marked(
        tab,
        Input::Click {
            at: [5, 6],
            button: Button::Left,
            count: 1,
            modifiers: 0,
        },
    )
    .unwrap();
    marked(
        tab,
        Input::Scroll {
            at: [1, 1],
            dx: 0,
            dy: 300,
        },
    )
    .unwrap();
    marked(
        tab,
        Input::Capture {
            capture: Capture::Full,
        },
    )
    .unwrap();
    let names: Vec<_> = tab.calls.iter().map(|c| c.0.as_str()).collect();
    let mut sessions = names.split(|n| *n == "session").skip(1);
    for _ in 0..3 {
        let session = sessions.next().unwrap();
        assert_eq!(
            session[0], "Emulation.setDeviceMetricsOverride",
            "{names:?}"
        );
        assert!(session.contains(&"Emulation.setEmulatedMedia"));
    }
    assert_eq!(tab.media.summary(), "390×844 · dark");
    marked(tab, set(Emulation::Reset)).unwrap();
    assert!(tab.media.is_default());
    tab.calls.clear();
    marked(
        tab,
        Input::Capture {
            capture: Capture::Full,
        },
    )
    .unwrap();
    assert!(
        !tab.calls.iter().any(|c| c.0.starts_with("Emulation.")),
        "a tab that was reset gets no overrides"
    );
}

#[test]
fn an_emulation_the_browser_refuses_is_not_kept_for_later_actions() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    computer(tab, set(Emulation::ColorScheme { dark: true })).unwrap();
    tab.refuse = Some("Emulation.setTimezoneOverride");
    assert!(
        computer(
            tab,
            set(Emulation::Timezone {
                id: "Not/AZone".into()
            })
        )
        .is_err()
    );
    tab.refuse = None;
    tab.calls.clear();
    computer(
        tab,
        Input::Capture {
            capture: Capture::Full,
        },
    )
    .unwrap();
    let names: Vec<_> = tab.calls.iter().map(|c| c.0.as_str()).collect();
    assert!(
        !names.contains(&"Emulation.setTimezoneOverride"),
        "{names:?}"
    );
    assert!(
        names.contains(&"Emulation.setEmulatedMedia"),
        "the dark scheme stays"
    );
    // A reset that fails part way keeps what was set.
    tab.refuse = Some("Emulation.setLocaleOverride");
    assert!(computer(tab, set(Emulation::Reset)).is_err());
    tab.refuse = None;
    tab.calls.clear();
    computer(
        tab,
        Input::Capture {
            capture: Capture::Full,
        },
    )
    .unwrap();
    assert!(
        tab.calls
            .iter()
            .any(|c| c.0 == "Emulation.setEmulatedMedia")
    );
}

#[test]
fn light_is_asked_for_apart_from_the_hosts_own_setting() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    let scheme = |tab: &Tab| {
        tab.calls
            .iter()
            .rev()
            .find(|c| c.0 == "Emulation.setEmulatedMedia")
            .map(|c| c.1["features"].clone())
    };
    computer(tab, set(Emulation::ColorScheme { dark: false })).unwrap();
    assert_eq!(
        scheme(tab),
        Some(json!([{"name":"prefers-color-scheme","value":"light"}]))
    );
    tab.calls.clear();
    computer(tab, set(Emulation::Reset)).unwrap();
    assert_eq!(scheme(tab), Some(json!([])));
}

#[test]
fn an_emulation_that_fails_part_way_is_taken_back_from_the_live_session() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    computer(tab, set(Emulation::ColorScheme { dark: true })).unwrap();
    // The size goes through, then the touch setting is refused.
    tab.refuse_once = Some("Emulation.setTouchEmulationEnabled");
    assert!(
        computer(
            tab,
            set(Emulation::Viewport {
                width: 390,
                height: 844,
                dpr: 300,
                mobile: true,
                touch: true
            })
        )
        .is_err()
    );
    assert!(
        !tab.live.contains_key("viewport"),
        "the browser kept half of it: {:?}",
        tab.live.keys().collect::<Vec<_>>()
    );
    assert!(
        tab.live.contains_key("media"),
        "what was accepted before stays"
    );
    assert_eq!(tab.media.summary(), "dark");
}

fn emulating_tab() -> (Tab, Kept) {
    let mut tab = Tab::default();
    let kept = Kept::default();
    computer(
        &mut tab,
        Input::Emulate {
            emulation: Emulation::Viewport {
                width: 390,
                height: 844,
                dpr: 300,
                mobile: true,
                touch: true,
            },
        },
    )
    .unwrap();
    let (state, epoch) = kept.begin();
    assert!(state.is_default());
    kept.finish(epoch, tab.media.clone());
    (tab, kept)
}

#[test]
fn clear_reaches_the_live_session_and_wins_over_an_action_in_flight() {
    let (mut tab, kept) = emulating_tab();
    assert_eq!(kept.summary(), "390×844");
    assert!(tab.live.contains_key("viewport"));
    // An action began before the person pressed Clear.
    let (in_flight, epoch) = kept.begin();
    assert!(kept.clear());
    assert_eq!(kept.summary(), "", "the strip goes at once");
    let held = kept.running();
    kept.settle(&held, &mut tab, "tab").unwrap();
    drop(held);
    // It ends afterwards and offers its older state back.
    kept.finish(epoch, in_flight);
    assert_eq!(kept.summary(), "", "a Clear wins over an action in flight");
    assert!(
        tab.live.is_empty(),
        "the tab itself is back: {:?}",
        tab.live.keys().collect::<Vec<_>>()
    );
    assert!(!kept.clear(), "nothing left to clear");
}

#[test]
fn a_clear_the_browser_refuses_leaves_the_tab_marked_as_emulating() {
    let (mut tab, kept) = emulating_tab();
    tab.refuse = Some("Emulation.clearDeviceMetricsOverride");
    assert!(kept.clear());
    let held = kept.running();
    assert!(kept.settle(&held, &mut tab, "tab").is_err());
    assert_eq!(kept.summary(), "390×844", "still emulating, and says so");
    assert!(tab.live.contains_key("viewport"));
    tab.refuse = None;
    assert!(kept.clear());
    kept.settle(&held, &mut tab, "tab").unwrap();
    assert!(tab.live.is_empty());
}

#[test]
fn a_reset_cut_short_by_the_next_action_is_done_by_that_action_first() {
    let (mut tab, kept) = emulating_tab();
    assert!(kept.clear());
    // The next action's channel took over before the reset could run: its channel is cancelled.
    let held = kept.running();
    tab.takeover = true;
    assert!(kept.settle(&held, &mut tab, "tab").is_err());
    assert_eq!(
        kept.summary(),
        "",
        "the Clear is not lost, and the marker stays gone"
    );
    assert!(
        tab.live.contains_key("viewport"),
        "the page is still emulated"
    );
    // The action that cut it short starts with the reset.
    tab.takeover = false;
    kept.settle(&held, &mut tab, "tab").unwrap();
    assert!(
        tab.live.is_empty(),
        "{:?}",
        tab.live.keys().collect::<Vec<_>>()
    );
    // And once it is done, nothing is left to do.
    tab.calls.clear();
    kept.settle(&held, &mut tab, "tab").unwrap();
    assert!(tab.calls.is_empty());
}

#[test]
fn a_change_of_phone_or_touch_says_the_page_needs_loading_again() {
    let tab = &mut Tab::default();
    let set = |emulation| Input::Emulate { emulation };
    let size = |width, mobile, touch| Emulation::Viewport {
        width,
        height: 800,
        dpr: 100,
        mobile,
        touch,
    };
    // A narrower desktop window changes nothing the page reads only when it loads.
    let said = computer(tab, set(size(390, false, false))).unwrap();
    assert!(!said.contains("load the page again"), "{said}");
    let said = computer(tab, set(size(320, false, false))).unwrap();
    assert!(!said.contains("load the page again"), "{said}");
    // A phone has touch and its own layout, both read as the page loads.
    let said = computer(tab, set(size(390, true, true))).unwrap();
    assert!(said.contains("load the page again"), "{said}");
    let said = computer(tab, set(size(375, true, true))).unwrap();
    assert!(
        !said.contains("load the page again"),
        "same kind of screen: {said}"
    );
    // Putting it back is the same.
    let said = computer(tab, set(Emulation::Reset)).unwrap();
    assert!(said.contains("load the page again"), "{said}");
    let said = computer(tab, set(Emulation::Reset)).unwrap();
    assert!(!said.contains("load the page again"), "{said}");
}

#[test]
fn a_clear_that_could_not_start_reads_as_clearing_and_is_retried_until_done() {
    let (mut tab, kept) = emulating_tab();
    assert!(!kept.clearing());
    assert!(kept.clear());
    assert!(
        kept.clearing(),
        "the strip says so, never an emulated page with no strip"
    );
    // The page had no channel to reset on: the claim is given back and tried again.
    assert!(kept.begin_settle());
    assert!(!kept.begin_settle(), "one worker at a time");
    kept.end_settle();
    assert!(kept.clearing(), "still pending");
    assert!(kept.begin_settle());
    let held = kept.running();
    kept.settle(&held, &mut tab, "tab").unwrap();
    kept.end_settle();
    assert!(!kept.clearing());
    assert!(tab.live.is_empty());
}

#[test]
fn a_browser_that_does_not_keep_the_scheme_between_actions_does_not_say_it_does() {
    let e = Emulated {
        viewport: Some((390, 844, 300, true, true)),
        scheme: Some(true),
        reduced_motion: true,
        cpu: Some(4),
        ..Default::default()
    };
    assert_eq!(e.summary(), "390×844 · dark · reduced motion · CPU ÷4");
    assert_eq!(
        e.summary_for(false),
        "390×844 · dark in actions · reduced motion in actions · CPU ÷4",
        "size and CPU hold between actions; the media settings do not"
    );
}
