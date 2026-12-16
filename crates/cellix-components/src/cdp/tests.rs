//! Drive the same command boundary both Chromium transports use.
use super::*;

#[derive(Default)]
struct Tab {
    console: Console,
    loader: u32,
    private: bool,
    takeover: bool,
    events: Vec<Value>,
    clips: Vec<Value>,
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
                    _ => json!({"x":44,"y":56}),
                };
                json!({"result":{"value":value}})
            }
            "Input.dispatchMouseEvent" | "Input.dispatchKeyEvent" | "Input.insertText" => {
                self.events.push(params);
                json!({})
            }
            "Page.captureScreenshot" => {
                self.clips.push(params["clip"].clone());
                json!({"data":"png"})
            }
            _ => panic!("unexpected action {method}"),
        })
    }

    fn console(&mut self) -> &mut Console {
        &mut self.console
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
