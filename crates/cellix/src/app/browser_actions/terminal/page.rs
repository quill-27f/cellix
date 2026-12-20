//! Discover the exact PTY that Cellix spawned. A second workspace can
//! have the same pane number. Never fall back to a default browser.
use super::{Document, Verb, Work, site};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod devtools;
use devtools::Page;
#[cfg(test)]
pub(crate) use devtools::pretend_emulating;
pub(crate) use devtools::{clear_emulation, emulation_summary};

#[derive(Deserialize)]
struct Browser {
    tty: Option<String>,
    pane: Option<Pane>,
    socket: PathBuf,
    #[serde(rename = "cdpPort")]
    port: Option<u16>,
}

#[derive(Deserialize)]
struct Pane {
    tab: String,
    pane: String,
}

#[derive(Deserialize)]
struct Tab {
    id: u64,
    active: bool,
    #[serde(rename = "targetId")]
    target: Option<String>,
}

impl Browser {
    fn control(&self, mut message: Value) -> Result<Value, String> {
        let id = std::process::id().to_string();
        message["id"] = json!(id);
        let send = || -> std::io::Result<Value> {
            let mut socket = UnixStream::connect(&self.socket)?;
            let timeout = Some(Duration::from_secs(3));
            socket.set_write_timeout(timeout)?;
            socket.set_read_timeout(timeout)?;
            writeln!(socket, "{message}")?;
            let mut line = String::new();
            BufReader::new(socket.take(2 << 20)).read_line(&mut line)?;
            Ok(serde_json::from_str(&line)?)
        };
        let mut reply = send().map_err(|e| format!("terminal-browser did not answer ({e})"))?;
        if reply["id"] != id || reply["ok"] != true {
            return Err("terminal-browser refused the tab request".into());
        }
        Ok(reply["data"].take())
    }

    fn tabs(&self) -> Result<Vec<Tab>, String> {
        let mut data = self.control(json!({"cmd":"targets"}))?;
        let tabs: Vec<Tab> = serde_json::from_value(data["tabs"].take())
            .map_err(|_| "Could not read the browser tab list")?;
        let open: Vec<Option<&str>> = tabs.iter().map(|t| t.target.as_deref()).collect();
        if let Some(port) = self.port {
            devtools::forget_closed(port, &open);
        }
        Ok(tabs)
    }

    fn target(&self, id: Option<u64>) -> Result<Tab, String> {
        self.tabs()?
            .into_iter()
            .find(|t| id.map_or(t.active, |id| t.id == id))
            .ok_or_else(|| "Choose an existing tab from cellix browser tabs".into())
    }

    fn connect(&self, tab: &Tab, work: &Work) -> Result<Page, String> {
        let port = self
            .port
            .ok_or("This terminal-browser has no page connection")?;
        let target = tab.target.as_deref().ok_or("The tab is still starting")?;
        Page::connect(port, target, work.cancelled.clone())
    }
}

// A shared daemon isn't a child of the second pane's launcher, so
// getCurrentPane can identify only the Cellix tab. Require the exact
// controlling terminal even when the pane number matches.
fn in_pane(browsers: Vec<Browser>, pane: &str, tty: &str) -> Result<Option<Browser>, String> {
    use crate::browser_socket::{NO_PANE, TAB};
    let mut here = browsers.into_iter().filter(|b| {
        b.tty.as_deref() == Some(tty)
            && b.pane
                .as_ref()
                .is_some_and(|p| p.tab == TAB && (p.pane == pane || p.pane == NO_PANE))
    });
    let choice = here.next();
    if here.next().is_some() {
        return Err("More than one browser claims this pane".into());
    }
    Ok(choice)
}

impl Work {
    fn list(&self, tty: &str) -> Result<Option<Browser>, String> {
        let mut file = tempfile::tempfile().map_err(|e| e.to_string())?;
        let output = file.try_clone().map_err(|e| e.to_string())?;
        let mut child = Command::new(&self.program)
            .args(["ls", "--json"])
            .env(crate::browser_socket::VAR, &self.socket)
            .stdin(Stdio::null())
            .stdout(output)
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let end = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                if !status.success() {
                    return Err("terminal-browser ls failed".into());
                }
                break;
            }
            if self.check().is_err() || Instant::now() >= end {
                let _ = child.kill();
                let _ = child.wait();
                return Err("terminal-browser did not list its tabs in time".into());
            }
            thread::sleep(Duration::from_millis(20));
        }
        file.rewind().map_err(|e| e.to_string())?;
        #[derive(Deserialize)]
        struct List {
            browsers: Vec<Browser>,
        }
        let list: List = serde_json::from_reader(file.take(2 << 20))
            .map_err(|_| "Cannot read terminal-browser ls --json")?;
        in_pane(list.browsers, &self.pane.to_string(), tty)
    }

    fn discover(&self) -> Result<Browser, String> {
        let tty = Command::new(if cfg!(target_os = "macos") {
            "/bin/ps"
        } else {
            "/usr/bin/ps"
        })
        .args(["-p", &self.pid.to_string(), "-o", "tty="])
        .output()
        .map_err(|e| e.to_string())?;
        let name = String::from_utf8_lossy(&tty.stdout);
        let name = name.trim().trim_start_matches("/dev/");
        if !tty.status.success() || name.is_empty() || name.starts_with('?') || name == "-" {
            return Err("Could not identify the browser terminal".into());
        }
        let tty = format!("/dev/{name}");
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            self.check()?;
            if let Some(instance) = self.list(&tty)? {
                return Ok(instance);
            }
            if Instant::now() >= end {
                return Err("No terminal-browser registered in this pane".into());
            }
            thread::sleep(Duration::from_millis(150));
        }
    }

    pub(super) fn execute(&mut self) -> Result<String, String> {
        let action = self.task.action.clone();
        let choice = if let Some(address) = action.verb.destination() {
            Some(self.approve(&site(address)?, None)?)
        } else {
            None
        };
        let browser = self.discover()?;
        if action.verb == Verb::Tabs {
            let rows: Vec<_> = browser
                .tabs()?
                .iter()
                .map(|t| json!({"id":t.id,"active":t.active}))
                .collect();
            return Ok(json!(rows).to_string());
        }
        let dest = action.verb.destination();
        let mut page = None;
        let mut doc = None;
        let mut tab = None;
        if !matches!(action.verb, Verb::Open { .. }) {
            let found = browser.target(action.tab)?;
            if dest.is_none() {
                let mut current = browser.connect(&found, self)?;
                doc = Some(current.document()?);
                page = Some(current);
            }
            tab = Some(found);
        }
        let origin = if let Some(url) = dest {
            site(url)?
        } else {
            doc.as_ref().ok_or("Missing page")?.origin.clone()
        };
        let once = if let Some(choice) = choice {
            choice
        } else {
            self.approve(&origin, doc.as_ref())?
        };
        self.driving()?;
        if let Verb::Open { url } = &action.verb {
            let reply = browser.control(json!({"cmd":"open-tab","url":url}))?;
            let id = reply["openedTab"].as_u64().ok_or("No new tab was opened")?;
            tab = Some(browser.target(Some(id))?);
        }
        let tab = tab.ok_or("Missing browser tab")?;
        let id = tab.id;
        self.check()?;
        if !tab.active {
            browser.control(json!({"cmd":"activate-tab","tab":id}))?;
        }
        self.check()?;
        browser.control(json!({"cmd":"agent-touch","tab":id}))?;
        let result = (|| {
            self.check()?;
            let mut page = match page {
                Some(page) => page,
                None => browser.connect(&tab, self)?,
            };
            let loader = if let Verb::Navigate { url } = &action.verb {
                page.navigate(url)?
            } else {
                None
            };
            let current = if choice.is_some() {
                let end = Instant::now() + Duration::from_secs(12);
                loop {
                    self.check()?;
                    if let Ok(doc) = page.document() {
                        if doc.origin == origin
                            && loader.as_ref().is_none_or(|id| id == &doc.loader)
                        {
                            break doc;
                        }
                        if Instant::now() >= end {
                            return Err("Navigation ended on a different site".into());
                        }
                    }
                    if Instant::now() >= end {
                        return Err("The browser did not finish loading this page".into());
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            } else {
                let now = page.document()?;
                if doc.as_ref() != Some(&now) {
                    return Err("The page changed. Request permission again".into());
                }
                now
            };
            self.check()?;
            self.once.retain(|d| d.target != current.target);
            if once {
                self.once.push(current.clone());
            }
            match action.verb {
                Verb::Open { .. } | Verb::Navigate { .. } | Verb::Select => Ok(format!("Tab {id}")),
                Verb::Close => {
                    browser.control(json!({"cmd":"close-tab","tab":id}))?;
                    Ok(format!("Closed tab {id}"))
                }
                verb => page.act(verb, &current),
            }
        })();
        // The page has gone, and its emulation is kept: tell the window what the tab is now.
        let _ = self.events.send(super::Notice::Emulating(
            browser.port,
            emulation_summary(browser.port),
        ));
        // Equivalent to terminal-browser action done. Leave any following
        // human interaction to the person, even after a failed command.
        let _ = browser.control(json!({"cmd":"agent-release"}));
        result
    }
}

#[test]
fn the_shared_browser_daemon_must_match_the_exact_terminal() {
    use crate::browser_socket::{NO_PANE, TAB};
    let browser = |tty: &str, pane: &str| Browser {
        tty: Some(tty.into()),
        pane: Some(Pane {
            tab: TAB.into(),
            pane: pane.into(),
        }),
        socket: PathBuf::from(tty),
        port: None,
    };
    let other = || browser("/dev/pts/2", "1");
    let ours = || browser("/dev/pts/5", NO_PANE);
    let select = |list| in_pane(list, "1", "/dev/pts/5");
    assert!(
        select(vec![other(), browser("/dev/pts/5", "2")])
            .unwrap()
            .is_none()
    );
    let selected = select(vec![other(), ours()]).unwrap().unwrap();
    assert_eq!(selected.socket, PathBuf::from("/dev/pts/5"));
    assert!(select(vec![ours(), ours()]).is_err());
}
