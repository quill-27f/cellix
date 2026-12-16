//! Use the document endpoint advertised for this tab by terminal-browser.
//! The caller cannot supply a debugging endpoint or a script.
use super::{Document, Value, Verb, json, site};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

pub(super) struct Page {
    link: WebSocket<TcpStream>,
    target: String,
    request: u32,
    context: u64,
    url: String,
    frame: String,
    cancelled: Arc<AtomicBool>,
    lines: Vec<String>,
}

impl Page {
    pub(super) fn connect(
        port: u16,
        target: &str,
        cancelled: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        if target.is_empty() || !target.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid browser tab identifier".into());
        }
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream =
            TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
        let limit = Some(Duration::from_secs(4));
        stream.set_read_timeout(limit).map_err(|e| e.to_string())?;
        stream.set_write_timeout(limit).map_err(|e| e.to_string())?;
        let (link, _) = tungstenite::client(format!("ws://{addr}/devtools/page/{target}"), stream)
            .map_err(|_| "Could not connect to this browser tab")?;
        Ok(Self {
            link,
            target: target.into(),
            request: 0,
            context: 0,
            url: String::new(),
            frame: String::new(),
            cancelled,
            lines: Vec::new(),
        })
    }

    fn send(&mut self, method: &str, params: Value) -> Result<Value, String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err("The browser action was cancelled".into());
        }
        self.request += 1;
        let msg = json!({"id":self.request,"method":method,"params":params});
        self.link
            .send(Message::text(msg.to_string()))
            .map_err(|_| "Browser tab closed")?;
        let end = Instant::now() + Duration::from_secs(5);
        let mut main = None;
        while Instant::now() < end {
            let Message::Text(bytes) = self
                .link
                .read()
                .map_err(|_| "Browser tab disconnected or stopped answering")?
            else {
                continue;
            };
            let mut data: Value =
                serde_json::from_str(&bytes).map_err(|_| "Invalid browser response")?;
            if data["id"] == self.request {
                if data["error"].is_object() {
                    return Err(format!("The browser could not perform {method}"));
                }
                return Ok(data["result"].take());
            }
            // Runtime.enable replays buffered messages from subframes too.
            // Only the default world in the approved top frame may speak.
            if method != "Runtime.enable" {
                continue;
            }
            let p = &data["params"];
            if data["method"] == "Runtime.executionContextCreated" {
                let ctx = &p["context"];
                let aux = &ctx["auxData"];
                if aux["frameId"] == self.frame && aux["isDefault"] == true {
                    main = ctx["id"].as_u64();
                }
            }
            if data["method"] == "Runtime.consoleAPICalled"
                && main.is_some()
                && p["executionContextId"].as_u64() == main
                && let Some(args) = p["args"].as_array()
            {
                let words: Vec<_> = args
                    .iter()
                    .take(12)
                    .map(|a| {
                        let v = &a["value"];
                        if v.is_boolean() || v.is_number() {
                            v.to_string()
                        } else {
                            v.as_str().unwrap_or("[object]").chars().take(512).collect()
                        }
                    })
                    .collect();
                if self.lines.len() == 100 {
                    self.lines.remove(0);
                }
                self.lines.push(
                    format!(
                        "{}  {}",
                        p["type"].as_str().unwrap_or("log"),
                        words.join(" ")
                    )
                    .chars()
                    .take(512)
                    .collect(),
                );
            }
        }
        Err("Browser response timed out".into())
    }

    fn evaluate(&mut self, expression: &str) -> Result<Value, String> {
        let mut reply = self.send(
            "Runtime.evaluate",
            json!({"expression":expression,"contextId":self.context,"returnByValue":true}),
        )?;
        if reply["exceptionDetails"].is_object() {
            return Err("The browser could not apply this action".into());
        }
        Ok(reply["result"]["value"].take())
    }

    pub(super) fn document(&mut self) -> Result<Document, String> {
        let info = self.send("Page.getFrameTree", json!({}))?;
        let frame = &info["frameTree"]["frame"];
        let url = frame["url"].as_str().ok_or("Missing page address")?;
        let origin = site(url)?;
        if frame["unreachableUrl"].is_string() {
            return Err("Could not reach this site".into());
        }
        self.frame = frame["id"].as_str().ok_or("Missing top frame")?.to_owned();
        let context = self.send(
            "Page.createIsolatedWorld",
            json!({"frameId":frame["id"],"worldName":"Cellix page tools"}),
        )?;
        self.context = context["executionContextId"]
            .as_u64()
            .ok_or("No page context")?;
        let state = self.evaluate("[location.href,document.readyState,performance.timeOrigin]")?;
        if state[1] == "loading" {
            return Err("The page is loading".into());
        }
        self.url = state[0].as_str().ok_or("No page address")?.to_owned();
        if site(&self.url)? != origin {
            return Err("The page changed".into());
        }
        Ok(Document {
            origin,
            target: self.target.clone(),
            stamp: state[2].to_string(),
            loader: frame["loaderId"]
                .as_str()
                .ok_or("Missing page identity")?
                .into(),
        })
    }

    pub(super) fn navigate(&mut self, url: &str) -> Result<Option<String>, String> {
        let reply = self.send("Page.navigate", json!({"url":url}))?;
        if reply["errorText"].is_string() {
            return Err("Could not navigate to that page".into());
        }
        // A same-document navigation has no loader. Otherwise a matching
        // origin alone can still refer to the document we just left.
        Ok(reply["loaderId"].as_str().map(str::to_owned))
    }

    pub(super) fn act(&mut self, verb: Verb, approved: &Document) -> Result<String, String> {
        let doc = self.document()?;
        if &doc != approved {
            return Err("The approved document changed".into());
        }
        let result = match verb {
            Verb::Console => {
                self.send("Runtime.enable", json!({}))?;
                self.lines.join("\n")
            }
            Verb::Network => {
                let entries = self.evaluate(r#"
                    [...performance.getEntriesByType('navigation'), ...performance.getEntriesByType('resource')]
                    .filter(e => /^https?:/.test(e.name)).slice(-100)
                    .map(e => [e.initiatorType, new URL(e.name).pathname.slice(0,240),
                              e.responseStatus || '', Math.round(e.duration)+' ms'].join('  '))
                    .join('\n')"#)?;
                entries.as_str().ok_or("No network timings")?.to_owned()
            }
            _ => {
                let expression = format!(
                    "({})({},{})",
                    cellix_wire::browser::PAGE_SCRIPT,
                    json!(verb),
                    json!(self.url)
                );
                let reply = self.evaluate(&expression)?;
                if let Some(reason) = reply["error"].as_str() {
                    return Err(reason.to_owned());
                }
                let output = reply["output"].as_str().ok_or("No page response")?;
                if verb == Verb::Screenshot {
                    let picture = self.send(
                        "Page.captureScreenshot",
                        json!({"format":"png","captureBeyondViewport":false}),
                    )?;
                    picture["data"]
                        .as_str()
                        .ok_or("Missing screenshot")?
                        .to_owned()
                } else {
                    output.to_owned()
                }
            }
        };
        if !matches!(verb, Verb::Click { .. }) && self.document()? != doc {
            return Err("The page changed before the operation finished".into());
        }
        Ok(result)
    }
}

#[test]
fn the_browser_console_only_replays_the_approved_main_document() {
    use std::net::TcpListener;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut link = tungstenite::accept(stream).unwrap();
        let command = link.read().unwrap();
        let request: Value = serde_json::from_str(command.to_text().unwrap()).unwrap();
        assert_eq!(request["method"], "Runtime.enable");
        let mut emit = |event: Value| link.send(Message::text(event.to_string())).unwrap();
        for (id, frame, default) in [(1, "page", true), (2, "frame", true), (3, "page", false)] {
            emit(
                json!({"method":"Runtime.executionContextCreated","params":{"context":{
                     "id":id,"auxData":{"isDefault":default,"frameId":frame}
                }}}),
            );
        }
        for (id, line) in [
            (2, "iframe"),
            (1, "harvest"),
            (3, "extension"),
            (4, "past document"),
        ] {
            emit(json!({"method":"Runtime.consoleAPICalled","params":{
                "executionContextId":id,"type":"log","args":[{"value":line}]
            }}));
        }
        emit(json!({"id":request["id"],"result":{}}));
    });
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut page = Page::connect(port, "ABC", cancelled.clone()).unwrap();
    page.frame = "page".into();
    page.send("Runtime.enable", json!({})).unwrap();
    assert_eq!(page.lines, ["log  harvest"]);
    cancelled.store(true, Ordering::Release);
    assert!(
        page.send("Page.captureScreenshot", json!({}))
            .unwrap_err()
            .contains("cancelled")
    );
    server.join().unwrap();
}
