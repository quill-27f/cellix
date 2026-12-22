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
    computer::{Audit, Button, Capture, Emulation, Input},
    site,
};
use serde_json::{Value, json};
use std::time::Duration;

const RELOAD: &str = "load the page again (navigate to it) for touch and the phone layout to apply";

/// How a tab has been told to look and behave for a check. The host keeps one per tab, because
/// DevTools drops every override when its session ends; `act` applies it again at the start of
/// each session, so emulation lasts until `Reset` or until the tab closes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Emulated {
    /// Width, height, device pixel ratio in hundredths, mobile, touch.
    pub viewport: Option<(u32, u32, u16, bool, bool)>,
    /// `Some(true)` dark, `Some(false)` light asked for on purpose, `None` the host's own.
    pub scheme: Option<bool>,
    pub reduced_motion: bool,
    pub forced_colors: bool,
    pub print: bool,
    pub cpu: Option<u8>,
    /// Offline, latency, down, up.
    pub network: Option<(bool, u32, u32, u32)>,
    /// Latitude and longitude in millionths of a degree.
    pub geo: Option<(i32, i32)>,
    pub timezone: Option<String>,
    pub locale: Option<String>,
}

impl Emulated {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// What the person sees on the tab while it is emulated.
    pub fn summary(&self) -> String {
        self.summary_for(true)
    }

    /// The same, for a browser whose page-media settings (colour scheme, motion, colours, print)
    /// do not outlast an action: the terminal browser's Electron ends a DevTools session with
    /// the page back as it was, so those are said to hold in actions only.
    pub fn summary_for(&self, media_holds: bool) -> String {
        let mut parts = vec![];
        if let Some((w, h, ..)) = self.viewport {
            parts.push(format!("{w}×{h}"));
        }
        for (on, name) in [
            (self.scheme == Some(true), "dark"),
            (self.scheme == Some(false), "light"),
            (self.reduced_motion, "reduced motion"),
            (self.forced_colors, "forced colors"),
            (self.print, "print"),
        ] {
            if on {
                parts.push(if media_holds {
                    name.into()
                } else {
                    format!("{name} in actions")
                });
            }
        }
        if let Some(rate) = self.cpu {
            parts.push(format!("CPU ÷{rate}"));
        }
        if let Some((offline, ..)) = self.network {
            parts.push(if offline { "offline" } else { "slow network" }.into());
        }
        if self.geo.is_some() {
            parts.push("location".into());
        }
        if let Some(zone) = &self.timezone {
            parts.push(zone.clone());
        }
        if let Some(tag) = &self.locale {
            parts.push(tag.clone());
        }
        parts.join(" · ")
    }

    fn media(&self) -> Value {
        let mut features = vec![];
        let mut add = |name: &str, on: bool, value: &str| {
            if on {
                features.push(json!({"name":name,"value":value}));
            }
        };
        add("prefers-color-scheme", self.scheme == Some(true), "dark");
        add("prefers-color-scheme", self.scheme == Some(false), "light");
        add("prefers-reduced-motion", self.reduced_motion, "reduce");
        add("forced-colors", self.forced_colors, "active");
        json!({"media":if self.print {"print"} else {""},"features":features})
    }
}

/// A tab's emulation as its host keeps it, shared by the draw thread (where Clear is pressed)
/// and the workers that run actions. A Clear empties it at once and bumps an epoch, so an action
/// that began before cannot write its older state back; the reset of the live DevTools session
/// (on Desktop it lasts as long as the tab) is left pending, and whichever worker runs next
/// does it first, before anything of its own. A reset cut short by another action's channel
/// stays pending; one the browser refuses puts the marker back.
#[derive(Default)]
pub struct Kept {
    state: std::sync::Mutex<KeptState>,
    running: std::sync::Mutex<()>,
    /// A worker is on its way to reset the live session.
    settling: std::sync::atomic::AtomicBool,
}

#[derive(Default)]
struct KeptState {
    emulated: Emulated,
    epoch: u64,
    /// What the tab was before a Clear whose reset has not gone through yet.
    pending: Option<Emulated>,
}

fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Kept {
    pub fn summary(&self) -> String {
        lock(&self.state).emulated.summary()
    }

    /// A Clear has emptied the tab's state but the live session is not reset yet: the strip
    /// says so, and the host keeps trying until it is.
    pub fn clearing(&self) -> bool {
        lock(&self.state).pending.is_some()
    }

    /// Claim the reset; false if a worker already has it. Pair with `end_settle`.
    pub fn begin_settle(&self) -> bool {
        use std::sync::atomic::Ordering::SeqCst;
        self.settling
            .compare_exchange(false, true, SeqCst, SeqCst)
            .is_ok()
    }

    pub fn end_settle(&self) {
        self.settling
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether the emulated size is a phone's, for the icon on the tab's strip.
    pub fn mobile(&self) -> bool {
        lock(&self.state).emulated.viewport.is_some_and(|v| v.3)
    }

    /// Held for the whole of an action, so a reset never runs in the middle of one.
    pub fn running(&self) -> std::sync::MutexGuard<'_, ()> {
        lock(&self.running)
    }

    /// The state an action starts from, and the epoch it must still be in to keep its changes.
    pub fn begin(&self) -> (Emulated, u64) {
        let state = lock(&self.state);
        (state.emulated.clone(), state.epoch)
    }

    pub fn finish(&self, epoch: u64, emulated: Emulated) {
        let mut state = lock(&self.state);
        if state.epoch == epoch {
            state.emulated = emulated;
        }
    }

    /// The tab stops being emulated at once. True if there was anything to clear; the live
    /// session is reset by `settle`.
    pub fn clear(&self) -> bool {
        let mut state = lock(&self.state);
        if state.emulated.is_default() && state.pending.is_none() {
            return false;
        }
        state.epoch += 1;
        let before = std::mem::take(&mut state.emulated);
        if state.pending.is_none() {
            state.pending = Some(before);
        }
        true
    }

    /// Reset the live session if a Clear left it pending, and confirm. The caller holds
    /// `running`, so no action is in the middle. If this channel was cut short the reset stays
    /// pending for the next worker; if the browser refuses it the tab is emulating still, so
    /// what it was is put back (unless something newer has happened) and the error returned.
    pub fn settle(
        &self,
        _running: &std::sync::MutexGuard<'_, ()>,
        transport: &mut impl Transport,
        target: &str,
    ) -> Result<(), String> {
        let (previous, epoch) = {
            let state = lock(&self.state);
            match &state.pending {
                Some(previous) => (previous.clone(), state.epoch),
                None => return Ok(()),
            }
        };
        let done = (|| {
            let context = current(transport, target)?;
            *transport.emulated() = Emulated::default();
            act(
                transport,
                target,
                Verb::Computer {
                    input: Input::Emulate {
                        emulation: Emulation::Reset,
                    },
                },
                &context.document,
            )
            .map(drop)
        })();
        let mut state = lock(&self.state);
        if state.epoch == epoch {
            match &done {
                Ok(()) => state.pending = None,
                Err(_) if transport.cancelled() => {}
                Err(_) => {
                    state.pending = None;
                    if state.emulated.is_default() {
                        state.emulated = previous;
                    }
                }
            }
        }
        done
    }
}

pub trait Transport {
    /// Check cancellation before every command, including after a wait.
    fn request(&mut self, method: &'static str, params: Value) -> Result<Value, String>;
    fn console(&mut self) -> &mut Console;
    /// The tab's emulation, kept by the host for as long as the tab lives.
    fn emulated(&mut self) -> &mut Emulated;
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

    /// Like `evaluate`, for an expression that answers with a promise.
    fn evaluate_awaited(&mut self, expression: String) -> Result<Value, String> {
        Self::result(self.send(
            "Runtime.evaluate",
            json!({"expression":expression,"contextId":self.context,"returnByValue":true,"awaitPromise":true}),
        )?)
    }

    /// What sticks out past the width the tab is emulating, then layout shifts and timings.
    /// The yardstick is the emulated width: a phone layout is made as wide as the content, so
    /// the page's own `innerWidth` would call every overflow fine.
    fn layout_audit(&mut self) -> Result<String, String> {
        let limit = match self.transport.emulated().viewport {
            Some((width, ..)) => json!(width),
            None => self.evaluate("document.documentElement.clientWidth".into())?,
        };
        let m = self.evaluate_awaited(format!("({})({limit})", include_str!("cdp/layout.js")))?;
        Ok(layout_report(&m))
    }

    /// What axe-core finds, run in the isolated world. The library is vendored unmodified
    /// (axe-core 4.11.4, https://registry.npmjs.org/axe-core/-/axe-core-4.11.4.tgz, MPL-2.0, its
    /// licence beside it); `axe.js` is our wrapper, which asks for the violations and the boxes.
    fn axe_audit(&mut self) -> Result<String, String> {
        let m = self.evaluate_awaited(format!(
            "{}\n;{}",
            include_str!("cdp/axe.min.js"),
            include_str!("cdp/axe.js")
        ))?;
        Ok(axe_report(&m))
    }

    /// Console errors, exceptions and requests that failed, from the page's own record.
    fn failures_audit(&mut self, frame: &str) -> Result<String, String> {
        self.transport.console().begin(frame);
        self.send("Runtime.enable", json!({}))?;
        self.send("Log.enable", json!({}))?;
        let mut out: Vec<String> = self
            .transport
            .console()
            .lines()
            .iter()
            .filter(|l| {
                ["error", "assert", "exception", "log-error"]
                    .iter()
                    .any(|k| l.split("  ").next() == Some(k))
            })
            .cloned()
            .collect();
        let requests = self.evaluate(
            r#"performance.getEntriesByType('resource')
            .filter(e => /^https?:/.test(e.name) && (e.responseStatus >= 400 ||
                (e.responseStatus === 0 && e.transferSize === 0 && e.decodedBodySize === 0 && e.duration > 0)))
            .slice(-50).map(e => [e.responseStatus || 'no answer', new URL(e.name).pathname.slice(0, 200)])"#
                .into(),
        )?;
        for r in requests.as_array().into_iter().flatten() {
            out.push(format!(
                "request  {}  {}",
                r[0].as_str()
                    .map_or_else(|| r[0].to_string(), str::to_owned),
                r[1].as_str().unwrap_or("")
            ));
        }
        Ok(if out.is_empty() {
            "No failures: no console errors, exceptions or failed requests".into()
        } else {
            format!("{} failures{}{}", out.len(), '\n', out.join("\n"))
        })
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

    /// Send everything the tab is meant to be emulating.
    fn apply(&mut self) -> Result<(), String> {
        let e = self.transport.emulated().clone();
        self.apply_state(e)
    }

    fn apply_state(&mut self, e: Emulated) -> Result<(), String> {
        if let Some((width, height, dpr, mobile, touch)) = e.viewport {
            self.send(
                "Emulation.setDeviceMetricsOverride",
                json!({"width":width,"height":height,"deviceScaleFactor":f64::from(dpr)/100.,"mobile":mobile,
                "screenWidth":width,"screenHeight":height}),
            )?;
            self.send(
                "Emulation.setTouchEmulationEnabled",
                // A phone has a touch screen, and the mobile configuration needs it switched on.
                json!({"enabled":touch || mobile,"maxTouchPoints":if touch || mobile {5} else {1},
                "configuration":if mobile {"mobile"} else {"desktop"}}),
            )?;
            self.send(
                "Emulation.setEmitTouchEventsForMouse",
                json!({"enabled":touch || mobile,"configuration":if mobile {"mobile"} else {"desktop"}}),
            )?;
        }
        if e.scheme.is_some() || e.reduced_motion || e.forced_colors || e.print {
            self.send("Emulation.setEmulatedMedia", e.media())?;
        }
        if let Some(rate) = e.cpu {
            self.send("Emulation.setCPUThrottlingRate", json!({"rate":rate}))?;
        }
        if let Some((offline, latency, down, up)) = e.network {
            self.send(
                "Network.emulateNetworkConditions",
                json!({"offline":offline,"latency":latency,
                "downloadThroughput":down,"uploadThroughput":up}),
            )?;
        }
        if let Some((lat, lon)) = e.geo {
            self.send(
                "Emulation.setGeolocationOverride",
                json!({"latitude":f64::from(lat)/1e6,"longitude":f64::from(lon)/1e6,"accuracy":10}),
            )?;
        }
        if let Some(id) = e.timezone {
            self.send("Emulation.setTimezoneOverride", json!({"timezoneId":id}))?;
        }
        if let Some(tag) = e.locale {
            self.send("Emulation.setLocaleOverride", json!({"locale":tag}))?;
        }
        Ok(())
    }

    /// Every override back to the browser's own, on the live session.
    fn clear_live(&mut self) -> Result<(), String> {
        self.send("Emulation.clearDeviceMetricsOverride", json!({}))?;
        self.send(
            "Emulation.setTouchEmulationEnabled",
            json!({"enabled":false}),
        )?;
        self.send(
            "Emulation.setEmitTouchEventsForMouse",
            json!({"enabled":false}),
        )?;
        self.send("Emulation.setEmulatedMedia", Emulated::default().media())?;
        self.send("Emulation.setCPUThrottlingRate", json!({"rate":1}))?;
        self.send(
            "Network.emulateNetworkConditions",
            json!({"offline":false,"latency":0,
            "downloadThroughput":-1,"uploadThroughput":-1}),
        )?;
        self.send("Emulation.setGeolocationOverride", json!({}))?;
        self.send("Emulation.setTimezoneOverride", json!({"timezoneId":""}))?;
        self.send("Emulation.setLocaleOverride", json!({"locale":""}))
            .map(drop)
    }

    fn emulate(&mut self, what: &Emulation) -> Result<String, String> {
        if matches!(what, Emulation::Reset) {
            let phone = self
                .transport
                .emulated()
                .viewport
                .is_some_and(|v| v.3 || v.4);
            self.clear_live()?;
            // Only a reset that went through forgets what the tab was told.
            *self.transport.emulated() = Emulated::default();
            return Ok(if phone {
                format!("Emulation cleared; {RELOAD}")
            } else {
                "Emulation cleared".into()
            });
        }
        let mut e = self.transport.emulated().clone();
        let screen = |e: &Emulated| e.viewport.is_some_and(|v| v.3 || v.4);
        let was_phone = screen(&e);
        match what {
            Emulation::Viewport {
                width,
                height,
                dpr,
                mobile,
                touch,
            } => e.viewport = Some((*width, *height, *dpr, *mobile, *touch)),
            Emulation::ColorScheme { dark } => e.scheme = Some(*dark),
            Emulation::ReducedMotion { on } => e.reduced_motion = *on,
            Emulation::ForcedColors { on } => e.forced_colors = *on,
            Emulation::Print { on } => e.print = *on,
            Emulation::Cpu { rate } => e.cpu = (*rate > 1).then_some(*rate),
            Emulation::Network {
                offline,
                latency,
                down,
                up,
            } => e.network = Some((*offline, *latency, *down, *up)),
            Emulation::Geo { lat, lon } => e.geo = Some((*lat, *lon)),
            Emulation::Timezone { id } => e.timezone = Some(id.clone()),
            Emulation::Locale { tag } => e.locale = Some(tag.clone()),
            Emulation::Reset => {}
        }
        // Keep it only once the browser has taken all of it: a refused setting must not be
        // sent again before every later action.
        if let Err(reason) = self.apply_state(e.clone()) {
            // A session that lasts as long as the tab keeps whatever it took before the refusal:
            // put it back to what the tab was, so the page is not left half-emulated.
            let before = self.transport.emulated().clone();
            if self
                .clear_live()
                .and_then(|()| self.apply_state(before))
                .is_err()
            {
                return Err(format!(
                    "{reason}; the page may keep part of it. Reset emulation to clear it"
                ));
            }
            return Err(reason);
        }
        let is_phone = screen(&e);
        *self.transport.emulated() = e;
        // A page reads whether it is on a touch phone as it loads.
        Ok(if is_phone != was_phone {
            format!("Emulating; {RELOAD}")
        } else {
            "Emulating".into()
        })
    }

    /// A screenshot beyond the viewport: the whole page, or one element. The size is in CSS
    /// pixels, one image pixel each, and bounded like every other capture.
    fn capture_beyond(&mut self, what: &Capture) -> Result<String, String> {
        let dpr = self
            .evaluate("[innerWidth,innerHeight,devicePixelRatio,scrollX,scrollY]".into())?[2]
            .as_f64()
            .filter(|n| *n > 0.)
            .ok_or("No device scale")?;
        let (x, y, width, height) = match what {
            Capture::Full => {
                let size = &self.send("Page.getLayoutMetrics", json!({}))?["cssContentSize"];
                let (w, h) = (
                    size["width"].as_f64().ok_or("No page size")?,
                    size["height"].as_f64().ok_or("No page size")?,
                );
                (0., 0., w, h)
            }
            Capture::Element { selector } => {
                let mut action = json!({"measure":true});
                if let Some(id) = selector.strip_prefix("@e") {
                    action["ref"] = json!(
                        id.parse::<u32>()
                            .map_err(|_| "Expected a reference from tree")?
                    );
                } else {
                    action["selector"] = json!(selector);
                }
                let b = self.inspect(action)?["box"].take();
                let n = |i: usize| b[i].as_f64().ok_or("This element has no size");
                (n(0)?, n(1)?, n(2)? - n(0)?, n(3)? - n(1)?)
            }
        };
        if width < 1. || height < 1. {
            return Err("There is nothing to capture".into());
        }
        if width * height > 32_000_000. {
            return Err("Capture a smaller region".into());
        }
        let image = self.send(
            "Page.captureScreenshot",
            json!({"format":"png","clip":{"x":x,"y":y,"width":width,"height":height,"scale":1./dpr},
            "captureBeyondViewport":true,"fromSurface":true}),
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
            Input::Emulate { emulation } => self.emulate(emulation),
            Input::Capture { capture } => self.capture_beyond(capture),
            Input::Audit { audit } => match audit {
                Audit::Layout => self.layout_audit(),
                Audit::Axe => self.axe_audit(),
                Audit::Failures => Err("Failures are read with the document".into()),
            },
            Input::Back | Input::Forward => self.history(matches!(input, Input::Forward)),
            Input::InteractiveTree => self.tree(None, true),
        }
    }
}

/// The words of a layout audit: overflow against the emulated width first, since that is
/// what a phone-sized check is for.
fn layout_report(m: &Value) -> String {
    let n = |k: &str| m[k].as_f64().unwrap_or(0.);
    let (content, limit) = (n("content"), n("limit"));
    let mut out = vec![];
    if content > limit {
        out.push(format!(
            "Overflow: the content is {content} px wide in {limit} px",
        ));
        for o in m["offenders"].as_array().into_iter().flatten() {
            out.push(format!(
                "  {}  {} to {} px",
                o[0].as_str().unwrap_or(""),
                o[1],
                o[2]
            ));
        }
    } else {
        out.push(format!(
            "No overflow: the content is {content} px wide in {limit} px"
        ));
    }
    out.push(format!(
        "Layout shift: {:.3} in {} shifts",
        n("shift") / 1000.,
        n("shifts")
    ));
    for w in m["worst"].as_array().into_iter().flatten() {
        out.push(format!(
            "  {:.3}  {}",
            w[0].as_f64().unwrap_or(0.) / 1000.,
            w[1].as_str().unwrap_or("")
        ));
    }
    if let Some(t) = m["timing"].as_object() {
        let say = |k: &str, name: &str| {
            t.get(k)
                .and_then(Value::as_f64)
                .map(|v| format!("{name} {v} ms"))
        };
        let words: Vec<_> = [
            say("ttfb", "first byte"),
            say("fcp", "first paint"),
            say("lcp", "largest paint"),
            say("dom", "DOM ready"),
            say("load", "load"),
        ]
        .into_iter()
        .flatten()
        .collect();
        out.push(format!("Timing: {}", words.join(", ")));
    }
    out.join("\n")
}

/// The words of an axe run: each violation with its impact, how many elements, and the
/// first few with their boxes (left, top, width, height in viewport CSS pixels).
fn axe_report(m: &Value) -> String {
    let violations = m["violations"].as_array().map_or(&[][..], Vec::as_slice);
    let version = m["version"].as_str().unwrap_or("");
    if violations.is_empty() {
        return format!("axe {version}: no violations");
    }
    let mut out = vec![format!("axe {version}: {} violations", violations.len())];
    for v in violations {
        out.push(format!(
            "{}  {}  {} element{}  {}",
            v["impact"].as_str().unwrap_or("minor"),
            v["id"].as_str().unwrap_or(""),
            v["total"],
            if v["total"] == 1 { "" } else { "s" },
            v["help"].as_str().unwrap_or("")
        ));
        for n in v["nodes"].as_array().into_iter().flatten() {
            let at = match n["box"].as_array() {
                Some(b) if b.len() == 4 => format!("  [{} {} {} {}]", b[0], b[1], b[2], b[3]),
                _ => String::new(),
            };
            out.push(format!("  {}{at}", n["target"].as_str().unwrap_or("")));
            if let Some(why) = n["why"].as_str().filter(|w| !w.is_empty()) {
                out.push(format!("    {why}"));
            }
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests;
