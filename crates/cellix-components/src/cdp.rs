//! Computer input shared by native Chromium and the pixel terminal's browser.
//! The caller owns consent and cancellation. Only this module decides which
//! DevTools commands and expressions an operation can issue.
mod document;
mod grants;
pub use grants::{Scope, SiteGrant};
mod keyboard;
pub use document::{Console, Context, Document, act, current};
mod tree;
use cellix_wire::browser::{
    Verb,
    computer::{Button, Input},
    site,
};
use serde_json::{Value, json};
use std::time::Duration;

pub trait Transport {
    /// Check cancellation before every command, including after a wait.
    fn request(&mut self, method: &'static str, params: Value) -> Result<Value, String>;
    fn console(&mut self) -> &mut Console;
    /// Notify the host of the focused field without exposing its value.
    fn highlight(&mut self, _bounds: [f64; 4]) {}
    fn cancelled(&self) -> bool;
}

struct Page<'a, T> {
    transport: &'a mut T,
    url: &'a str,
    context: u64,
}

impl<'a, T: Transport> Page<'a, T> {
    /// Use the isolated world created by the client for this exact loader.
    fn new(transport: &'a mut T, url: &'a str, context: u64) -> Self {
        Self {
            transport,
            url,
            context,
        }
    }

    fn send(&mut self, method: &'static str, params: Value) -> Result<Value, String> {
        if self.transport.cancelled() {
            return Err("The browser action was cancelled".into());
        }
        self.transport.request(method, params)
    }

    fn result(mut data: Value) -> Result<Value, String> {
        if data["exceptionDetails"].is_object() {
            return Err("The page did not answer this action".into());
        }
        let value = data["result"]["value"].take();
        if let Some(reason) = value["error"].as_str() {
            return Err(reason.into());
        }
        Ok(value)
    }

    fn evaluate(&mut self, expression: String) -> Result<Value, String> {
        Self::result(self.send(
            "Runtime.evaluate",
            json!({"expression":expression,"contextId":self.context,"returnByValue":true}),
        )?)
    }

    fn inspect(&mut self, action: Value) -> Result<Value, String> {
        let function = include_str!("cdp/target.js");
        if let Some(id) = action["ref"].as_u64() {
            let object = self.send(
                "DOM.resolveNode",
                json!({"backendNodeId":id,"executionContextId":self.context}),
            )?;
            let object = object["object"]["objectId"]
                .as_str()
                .ok_or("That element is no longer available")?;
            let reply = self.send(
                "Runtime.callFunctionOn",
                json!({"functionDeclaration":function,"objectId":object,
                "arguments":[{"value":self.url},{"value":action}],"returnByValue":true}),
            );
            let _ = self.send("Runtime.releaseObject", json!({"objectId":object}));
            return Self::result(reply?);
        }
        self.evaluate(format!("({function})({},{action})", json!(self.url)))
    }

    fn target(&mut self, selector: &str, edit: bool) -> Result<[u32; 2], String> {
        let mut action = json!({"edit":edit,"press":true});
        if let Some(id) = selector.strip_prefix("@e") {
            action["ref"] = json!(
                id.parse::<u32>()
                    .map_err(|_| "Expected a reference from tree")?
            );
        } else {
            action["selector"] = json!(selector);
        }
        let result = self.inspect(action)?;
        let at = |name: &str| {
            result[name]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Target outside the viewport")
        };
        Ok([at("x")?, at("y")?])
    }

    fn mouse(
        &mut self,
        kind: &str,
        [x, y]: [u32; 2],
        button: Option<Button>,
        count: u8,
        modifiers: u8,
    ) -> Result<(), String> {
        let name = match button {
            Some(Button::Left) => "left",
            Some(Button::Middle) => "middle",
            Some(Button::Right) => "right",
            None => "none",
        };
        let buttons = if kind == "mouseReleased" {
            0
        } else {
            match button {
                Some(Button::Left) => 1,
                Some(Button::Right) => 2,
                Some(Button::Middle) => 4,
                None => 0,
            }
        };
        self.send(
            "Input.dispatchMouseEvent",
            json!({"type":kind,"x":x,"y":y,"button":name,"buttons":buttons,
            "clickCount":count,"modifiers":modifiers}),
        )?;
        Ok(())
    }

    fn click(&mut self, at: [u32; 2], button: Button, count: u8, mods: u8) -> Result<(), String> {
        self.inspect(json!({"at":at,"press":true}))?;
        self.mouse("mouseMoved", at, None, 0, mods)?;
        for n in 1..=count {
            self.inspect(json!({"at":at,"press":true}))?;
            self.mouse("mousePressed", at, Some(button), n, mods)?;
            self.mouse("mouseReleased", at, Some(button), n, mods)?;
        }
        Ok(())
    }

    fn press(&mut self, chord: &str) -> Result<(), String> {
        let mut event = keyboard::key(chord)?;
        self.inspect(json!({"press":true}))?;
        event["type"] = json!(if event["text"] == "" {
            "rawKeyDown"
        } else {
            "keyDown"
        });
        self.send("Input.dispatchKeyEvent", event.clone())?;
        let fields = event.as_object_mut().unwrap();
        fields.remove("text");
        fields.remove("commands");
        event["type"] = json!("keyUp");
        self.send("Input.dispatchKeyEvent", event)?;
        Ok(())
    }

    fn insert(&mut self, text: &str) -> Result<String, String> {
        let focused = self.inspect(json!({"edit":true}))?;
        if let Ok(bounds) = serde_json::from_value(focused["box"].clone()) {
            self.transport.highlight(bounds);
        }
        self.send("Input.insertText", json!({"text":text}))?;
        Ok("Typed".into())
    }

    fn wheel(&mut self, at: [u32; 2], dx: i32, dy: i32) -> Result<String, String> {
        self.inspect(json!({"at":at}))?;
        self.send(
            "Input.dispatchMouseEvent",
            json!({"type":"mouseWheel","x":at[0],"y":at[1],"deltaX":dx,"deltaY":dy}),
        )?;
        Ok("Scrolled".into())
    }

    fn capture(&mut self, crop: Option<([u32; 2], [u32; 2])>) -> Result<String, String> {
        self.evaluate(format!(
            "({})({},{})",
            include_str!("cdp/read.js"),
            json!(Verb::Screenshot),
            json!(self.url)
        ))?;
        let v =
            self.evaluate("[innerWidth,innerHeight,devicePixelRatio,scrollX,scrollY]".into())?;
        let (w, h) = (
            v[0].as_u64().ok_or("No viewport")? as u32,
            v[1].as_u64().ok_or("No viewport")? as u32,
        );
        let dpr = v[2].as_f64().filter(|n| *n > 0.).ok_or("No device scale")?;
        let ([x, y], [right, bottom]) = crop.unwrap_or(([0, 0], [w, h]));
        if x >= right || y >= bottom || right > w || bottom > h {
            return Err("Choose a region inside the viewport".into());
        }
        let scale = if crop.is_some() { 2. } else { 1. };
        if f64::from(right - x) * f64::from(bottom - y) * scale * scale > 32_000_000. {
            return Err("Capture a smaller region".into());
        }
        let clip = json!({"x":f64::from(x)+v[3].as_f64().unwrap_or_default(),"y":f64::from(y)+v[4].as_f64().unwrap_or_default(),
            "width":right-x,"height":bottom-y,"scale":scale/dpr});
        let image = self.send(
            "Page.captureScreenshot",
            json!({"format":"png","clip":clip,"captureBeyondViewport":false,"fromSurface":true}),
        )?;
        Ok(image["data"]
            .as_str()
            .ok_or("Missing screenshot")?
            .to_owned())
    }

    fn history(&mut self, forward: bool) -> Result<String, String> {
        let h = self.send("Page.getNavigationHistory", json!({}))?;
        let index = h["currentIndex"].as_i64().ok_or("No history")? + if forward { 1 } else { -1 };
        let entry = &h["entries"][usize::try_from(index).map_err(|_| "No previous page")?];
        let url = entry["url"].as_str().ok_or("No history entry")?;
        if site(url)? != site(self.url)? {
            return Err("Open the destination separately to request site permission".into());
        }
        self.send(
            "Page.navigateToHistoryEntry",
            json!({"entryId":entry["id"]}),
        )?;
        Ok("Navigated".into())
    }

    fn act(&mut self, verb: &Verb) -> Result<String, String> {
        match verb {
            Verb::Click { selector } => {
                let at = self.target(selector, false)?;
                self.click(at, Button::Left, 1, 0)?;
                Ok("Clicked".into())
            }
            Verb::Type { selector, text } | Verb::Fill { selector, text } => {
                let at = self.target(selector, true)?;
                self.click(at, Button::Left, 1, 0)?;
                self.press(if matches!(verb, Verb::Fill { .. }) {
                    "ctrl+a"
                } else {
                    "End"
                })?;
                self.insert(text)
            }
            Verb::Scroll { pixels } => self.wheel([1, 1], 0, *pixels),
            Verb::Screenshot => self.capture(None),
            Verb::Tree => self.tree(None, false),
            Verb::Find { text } => self.tree(Some(text), false),
            Verb::Computer { input } => {
                input.validate()?;
                self.computer(input)
            }
            _ => Err("Unknown computer operation".into()),
        }
    }

    fn computer(&mut self, input: &Input) -> Result<String, String> {
        match input {
            Input::Click {
                at,
                button,
                count,
                modifiers,
            } => {
                self.click(*at, *button, *count, *modifiers)?;
                Ok("Clicked".into())
            }
            Input::Hover { at } => {
                self.inspect(json!({"at":at}))?;
                self.mouse("mouseMoved", *at, None, 0, 0)?;
                Ok("Moved".into())
            }
            Input::Drag { from, to } => {
                self.inspect(json!({"at":from,"press":true}))?;
                self.inspect(json!({"at":to,"press":true}))?;
                self.mouse("mouseMoved", *from, None, 0, 0)?;
                self.mouse("mousePressed", *from, Some(Button::Left), 1, 0)?;
                for step in 1..=12 {
                    let at = std::array::from_fn(|i| (from[i] * (12 - step) + to[i] * step) / 12);
                    self.mouse("mouseMoved", at, Some(Button::Left), 0, 0)?;
                }
                self.mouse("mouseReleased", *to, Some(Button::Left), 1, 0)?;
                Ok("Dragged".into())
            }
            Input::Scroll { at, dx, dy } => self.wheel(*at, *dx, *dy),
            Input::Type { text } => self.insert(text),
            Input::Key { chord } => {
                self.press(chord)?;
                Ok("Pressed".into())
            }
            Input::Wait { millis } => {
                let mut left = *millis;
                while left > 0 {
                    if self.transport.cancelled() {
                        return Err("The browser action was cancelled".into());
                    }
                    let pause = left.min(25);
                    std::thread::sleep(Duration::from_millis(pause.into()));
                    left -= pause;
                }
                Ok("Ready".into())
            }
            Input::Zoom { from, to } => self.capture(Some((*from, *to))),
            Input::Back | Input::Forward => self.history(matches!(input, Input::Forward)),
            Input::InteractiveTree => self.tree(None, true),
        }
    }
}

#[cfg(test)]
mod tests;
