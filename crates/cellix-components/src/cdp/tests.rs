//! Drive the same command boundary both Chromium transports use.
use super::*;
use cellix_wire::browser::computer::{Audit, Capture, Emulation};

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
    /// What the page's layout measurement answers, less its `limit`, which it is asked for.
    layout: Value,
    /// The requests the page's record holds that failed.
    failed: Value,
    /// What the axe wrapper answers.
    axe: Value,
    /// A page whose console and log hold nothing.
    quiet: bool,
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
                    "document.documentElement.clientWidth" => json!(900),
                    e if e.contains("layout-shift") => {
                        assert_eq!(params["awaitPromise"], true);
                        let limit: f64 = e
                            .rsplit('(')
                            .next()
                            .unwrap()
                            .trim_end_matches(')')
                            .parse()
                            .unwrap();
                        let mut m = self.layout.clone();
                        m["limit"] = json!(limit);
                        m
                    }
                    e if e.contains("axe.run") => {
                        assert_eq!(params["awaitPromise"], true);
                        assert!(
                            e.contains("axe v4."),
                            "the vendored library is part of what is run"
                        );
                        self.axe.clone()
                    }
                    e if e.contains("responseStatus") => self.failed.clone(),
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
            "Runtime.enable" if self.quiet => json!({}),
            "Log.enable" if self.quiet => json!({}),
            "Runtime.enable" => {
                let mut feed = |data: Value| self.console.event(&data);
                feed(
                    json!({"method":"Runtime.executionContextCreated","params":{"context":{"id":7,"auxData":{"frameId":"root","isDefault":true}}}}),
                );
                feed(
                    json!({"method":"Runtime.consoleAPICalled","params":{"type":"log","executionContextId":7,"args":[{"value":"hello"}]}}),
                );
                feed(
                    json!({"method":"Runtime.consoleAPICalled","params":{"type":"error","executionContextId":7,"args":[{"value":"boom"}]}}),
                );
                feed(
                    json!({"method":"Runtime.exceptionThrown","params":{"exceptionDetails":{"executionContextId":7,"text":"Uncaught","exception":{"description":"TypeError: x is undefined"}}}}),
                );
                json!({})
            }
            "Log.enable" => {
                self.console.event(&json!({"method":"Log.entryAdded","params":{"entry":{"level":"error","source":"network","text":"Failed to load resource: 404","url":"https://example.org/x.css"}}}));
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

fn audit(tab: &mut Tab, audit: Audit) -> String {
    computer(tab, Input::Audit { audit }).unwrap()
}

fn phone_with_content(width: u32) -> Tab {
    let mut tab = Tab {
        layout: json!({"content":width,"inner":width,"offenders":[["main > table.wide",10,width]],
            "shift":120,"shifts":2,"worst":[[90,"main > img.hero"]],
            "timing":{"ttfb":12,"dom":300,"load":410,"fcp":150,"lcp":220}}),
        ..Tab::default()
    };
    tab.media.viewport = Some((390, 844, 300, true, true));
    tab
}

#[test]
fn overflow_is_measured_against_the_emulated_width_not_the_pages_own() {
    // A phone layout is as wide as the content, so the page reports `inner` = 520 and would
    // see nothing wrong; the audit compares with the 390 the tab is emulating.
    let said = audit(&mut phone_with_content(520), Audit::Layout);
    assert!(
        said.contains("Overflow: the content is 520 px wide in 390 px"),
        "{said}"
    );
    assert!(said.contains("main > table.wide  10 to 520 px"), "{said}");
    assert!(said.contains("Layout shift: 0.120 in 2 shifts"), "{said}");
    assert!(said.contains("0.090  main > img.hero"), "{said}");
    assert!(said.contains("first byte 12 ms, first paint 150 ms, largest paint 220 ms, DOM ready 300 ms, load 410 ms"), "{said}");
}

#[test]
fn content_that_fits_the_emulated_width_is_no_overflow() {
    let said = audit(&mut phone_with_content(390), Audit::Layout);
    assert!(
        said.starts_with("No overflow: the content is 390 px wide in 390 px"),
        "{said}"
    );
}

#[test]
fn a_tab_that_isnt_emulating_is_measured_against_its_own_window() {
    let mut tab = phone_with_content(1000);
    tab.media.viewport = None;
    let said = audit(&mut tab, Audit::Layout);
    assert!(
        said.contains("Overflow: the content is 1000 px wide in 900 px"),
        "{said}"
    );
}

#[test]
fn failures_are_the_console_errors_exceptions_and_requests_that_did_not_answer() {
    let mut tab = Tab {
        failed: json!([[404, "/x.css"], ["no answer", "/api"]]),
        ..Tab::default()
    };
    let said = audit(&mut tab, Audit::Failures);
    assert!(said.starts_with("5 failures"), "{said}");
    for line in [
        "error  boom",
        "exception  TypeError: x is undefined",
        "log-error  Failed to load resource: 404 https://example.org/x.css",
        "request  404  /x.css",
        "request  no answer  /api",
    ] {
        assert!(said.contains(line), "{line} missing: {said}");
    }
    assert!(
        !said.contains("hello"),
        "a plain log is not a failure: {said}"
    );
}

#[test]
fn a_page_with_no_failures_says_so() {
    let mut tab = Tab {
        failed: json!([]),
        quiet: true,
        ..Tab::default()
    };
    assert_eq!(
        audit(&mut tab, Audit::Failures),
        "No failures: no console errors, exceptions or failed requests"
    );
}

#[test]
fn axe_findings_come_with_the_boxes_of_the_elements() {
    let mut tab = Tab {
        axe: json!({"version":"4.11.4","violations":[
            {"id":"color-contrast","impact":"serious","help":"Elements must have sufficient color contrast","total":7,
             "nodes":[{"target":"main > p.faint","box":[10,200,300,24],"why":"Element has insufficient color contrast of 2.1"}]},
            {"id":"image-alt","impact":"critical","help":"Images must have alternative text","total":1,
             "nodes":[{"target":"img.hero","box":null,"why":""}]}]}),
        ..Tab::default()
    };
    let said = audit(&mut tab, Audit::Axe);
    assert!(said.starts_with("axe 4.11.4: 2 violations"), "{said}");
    assert!(
        said.contains(
            "serious  color-contrast  7 elements  Elements must have sufficient color contrast"
        ),
        "{said}"
    );
    assert!(
        said.contains(
            "  main > p.faint  [10 200 300 24]\n    Element has insufficient color contrast of 2.1"
        ),
        "{said}"
    );
    assert!(
        said.contains("critical  image-alt  1 element  Images must"),
        "one element is not elements: {said}"
    );
    assert!(
        said.ends_with("\n  img.hero"),
        "an element with no box says no place: {said}"
    );
}

#[test]
fn a_page_axe_finds_nothing_wrong_with_says_so() {
    let mut tab = Tab {
        axe: json!({"version":"4.11.4","violations":[]}),
        ..Tab::default()
    };
    assert_eq!(audit(&mut tab, Audit::Axe), "axe 4.11.4: no violations");
}

#[test]
fn the_vendored_axe_is_the_unmodified_release_with_its_licence() {
    let source = include_str!("axe.min.js");
    assert!(
        source.starts_with("/*! axe v4.11.4\n * Copyright (c) 2015 - 2026 Deque Systems, Inc.")
    );
    assert!(
        include_str!("LICENSE-axe-core.txt").starts_with("Mozilla Public License, version 2.0")
    );
}
