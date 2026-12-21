//! Use the document endpoint advertised for this tab by terminal-browser.
//! The caller cannot supply a debugging endpoint or a script.
use super::{Document, Value, Verb, json};
use cellix_components::cdp;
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
    key: String,
    port: u16,
    epoch: u64,
    request: u32,
    cancelled: Arc<AtomicBool>,
    console: cdp::Console,
    emulated: cdp::Emulated,
}

/// Each tab's emulation, by DevTools target: it outlives the connection made for one action.
fn kept() -> std::sync::MutexGuard<'static, std::collections::HashMap<String, cdp::Emulated>> {
    static KEPT: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, cdp::Emulated>>,
    > = std::sync::OnceLock::new();
    KEPT.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// How many times each browser's emulation has been cleared. A page keeps its emulation only if
/// no Clear came in while its action ran.
fn epochs() -> std::sync::MutexGuard<'static, std::collections::HashMap<u16, u64>> {
    static EPOCHS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u16, u64>>> =
        std::sync::OnceLock::new();
    EPOCHS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn epoch_of(port: u16) -> u64 {
    epochs().get(&port).copied().unwrap_or(0)
}

/// What a page's action leaves behind when it ends, unless a Clear came in during it.
fn store(key: &str, port: u16, epoch: u64, emulated: &cdp::Emulated) {
    let mut kept = kept();
    if epoch_of(port) != epoch {
        return;
    }
    if emulated.is_default() {
        kept.remove(key);
    } else {
        kept.insert(key.to_owned(), emulated.clone());
    }
}

/// The keys of one browser's tabs: `port/target`.
fn of(port: Option<u16>) -> String {
    format!("{}/", port.unwrap_or(0))
}

/// What one browser's tabs are being made to look like, for the status bar.
pub(crate) fn emulation_summary(port: Option<u16>) -> String {
    let mine = of(port);
    let mut parts: Vec<String> = kept()
        .iter()
        .filter(|(key, _)| key.starts_with(&mine))
        // Electron leaves the page as it was when a DevTools session ends: its media settings hold
        // only while an action runs, and the bar does not claim more.
        .map(|(_, e)| e.summary_for(false))
        .filter(|s| !s.is_empty())
        .collect();
    parts.sort();
    parts.dedup();
    parts.join(" · ")
}

#[cfg(test)]
pub(crate) fn pretend_emulating(port: u16) {
    let now = cdp::Emulated {
        viewport: Some((390, 844, 300, true, true)),
        scheme: Some(true),
        ..Default::default()
    };
    kept().insert(format!("{port}/test"), now);
}

/// The person cleared one browser, or it exited: its tabs' next action starts without it, and
/// no other browser's tabs are touched.
pub(crate) fn clear_emulation(port: Option<u16>) {
    *epochs().entry(port.unwrap_or(0)).or_default() += 1;
    let mine = of(port);
    kept().retain(|key, _| !key.starts_with(&mine));
}

/// Closing a tab drops its emulation. A list with a tab the browser has not given a target to
/// yet (one loading, say) is not the whole list: nothing is dropped by it, or a page being
/// loaded would lose what it was told to be.
pub(super) fn forget_closed(port: u16, open: &[Option<&str>]) {
    if open.iter().any(Option::is_none) {
        return;
    }
    let mine = format!("{port}/");
    kept().retain(|key, _| {
        key.strip_prefix(&mine)
            .is_none_or(|target| open.contains(&Some(target)))
    });
}

impl Drop for Page {
    fn drop(&mut self) {
        store(&self.key, self.port, self.epoch, &self.emulated);
    }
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
            key: format!("{port}/{target}"),
            port,
            epoch: epoch_of(port),
            request: 0,
            cancelled,
            console: Default::default(),
            emulated: kept()
                .get(&format!("{port}/{target}"))
                .cloned()
                .unwrap_or_default(),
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
            // Runtime.enable replays buffered messages from subframes too, and Log.enable the
            // browser's own log. Only the default world in the approved top frame may speak.
            if method != "Runtime.enable" && method != "Log.enable" {
                continue;
            }
            self.console.event(&data);
        }
        Err("Browser response timed out".into())
    }

    pub(super) fn document(&mut self) -> Result<Document, String> {
        let target = self.target.clone();
        Ok(cdp::current(self, &target)?.document)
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
        let target = self.target.clone();
        cdp::act(self, &target, verb, approved)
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
    page.console.begin("page");
    page.send("Runtime.enable", json!({})).unwrap();
    assert_eq!(page.console.lines(), ["log  harvest"]);
    cancelled.store(true, Ordering::Release);
    assert!(
        page.send("Page.captureScreenshot", json!({}))
            .unwrap_err()
            .contains("cancelled")
    );
    server.join().unwrap();
}

impl cellix_components::cdp::Transport for Page {
    fn request(&mut self, method: &'static str, params: Value) -> Result<Value, String> {
        self.send(method, params)
    }
    fn console(&mut self) -> &mut cdp::Console {
        &mut self.console
    }
    fn emulated(&mut self) -> &mut cdp::Emulated {
        &mut self.emulated
    }
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_during_an_action_is_not_undone_when_the_action_ends() {
        let emulated = cdp::Emulated {
            scheme: Some(true),
            ..Default::default()
        };
        // The action began; the person pressed Clear; the action ends holding its older state.
        let began = epoch_of(31);
        pretend_emulating(31);
        clear_emulation(Some(31));
        store("31/ab", 31, began, &emulated);
        assert_eq!(emulation_summary(Some(31)), "");
        // An action that began after the Clear keeps what it set.
        store("31/ab", 31, epoch_of(31), &emulated);
        assert_eq!(emulation_summary(Some(31)), "dark in actions");
        clear_emulation(Some(31));
    }
}

#[test]
fn a_tab_list_with_a_tab_still_loading_does_not_make_the_others_forget_theirs() {
    let phone = cdp::Emulated {
        viewport: Some((390, 844, 300, true, true)),
        ..Default::default()
    };
    store("77/aa", 77, epoch_of(77), &phone);
    store("77/bb", 77, epoch_of(77), &phone);
    forget_closed(77, &[Some("aa"), None]);
    assert!(
        kept().contains_key("77/aa") && kept().contains_key("77/bb"),
        "the list was not whole: the tab being loaded may be bb"
    );
    forget_closed(77, &[Some("aa")]);
    assert!(kept().contains_key("77/aa"), "a tab still open keeps it");
    assert!(!kept().contains_key("77/bb"), "a tab that is gone does not");
    clear_emulation(Some(77));
}
