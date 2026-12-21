//! Scope browser access to the approved tab, origin, loader and document.
//! Recheck when an answer can contain data from the page.
use super::{Page, Transport, Value, Verb, json, site};

#[derive(Clone, PartialEq, Eq)]
pub struct Document {
    pub origin: String,
    pub target: String,
    stamp: String,
    pub loader: String,
}

#[derive(Default)]
pub struct Console {
    frame: String,
    main: Option<u64>,
    lines: Vec<String>,
}

impl Console {
    pub fn begin(&mut self, frame: &str) {
        *self = Self {
            frame: frame.into(),
            ..Default::default()
        }
    }
    pub fn lines(&self) -> &[String] {
        &self.lines
    }
    pub fn event(&mut self, data: &Value) {
        let p = &data["params"];
        if data["method"] == "Runtime.executionContextCreated" {
            let ctx = &p["context"];
            let aux = &ctx["auxData"];
            if aux["frameId"] == self.frame && aux["isDefault"] == true {
                self.main = ctx["id"].as_u64();
            }
        }
        let note = |lines: &mut Vec<String>, line: String| {
            if lines.len() == 100 {
                lines.remove(0);
            }
            lines.push(line.chars().take(512).collect());
        };
        if data["method"] == "Runtime.exceptionThrown" {
            let d = &p["exceptionDetails"];
            if self.main.is_some() && d["executionContextId"].as_u64() == self.main {
                let what = d["exception"]["description"]
                    .as_str()
                    .or(d["text"].as_str())
                    .unwrap_or("exception");
                note(&mut self.lines, format!("exception  {what}"));
            }
        }
        if data["method"] == "Log.entryAdded" {
            let e = &p["entry"];
            if let Some(level) = e["level"].as_str()
                && e["source"] != "javascript"
            {
                note(
                    &mut self.lines,
                    format!(
                        "log-{level}  {} {}",
                        e["text"].as_str().unwrap_or(""),
                        e["url"].as_str().unwrap_or("")
                    ),
                );
            }
        }
        if data["method"] == "Runtime.consoleAPICalled"
            && self.main.is_some()
            && p["executionContextId"].as_u64() == self.main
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
}

pub struct Context {
    pub document: Document,
    pub url: String,
    frame: String,
    id: u64,
}

pub fn current(transport: &mut impl Transport, target: &str) -> Result<Context, String> {
    let info = transport.request("Page.getFrameTree", json!({}))?;
    let frame = &info["frameTree"]["frame"];
    let url = frame["url"].as_str().ok_or("Missing page address")?;
    let origin = site(url)?;
    if frame["unreachableUrl"].is_string() {
        return Err("Could not reach this site".into());
    }
    let frame_id = frame["id"].as_str().ok_or("Missing top frame")?.to_owned();
    let context = transport.request(
        "Page.createIsolatedWorld",
        json!({"frameId":frame["id"],"worldName":"Cellix page tools"}),
    )?;
    let id = context["executionContextId"]
        .as_u64()
        .ok_or("No page context")?;
    let state = Page::new(transport, url, id)
        .evaluate("[location.href,document.readyState,performance.timeOrigin]".into())?;
    if state[1] == "loading" {
        return Err("The page is loading".into());
    }
    let location = state[0].as_str().ok_or("No page address")?.to_owned();
    if site(&location)? != origin {
        return Err("The page changed".into());
    }

    Ok(Context {
        url: location,
        frame: frame_id,
        id,
        document: Document {
            origin,
            target: target.to_owned(),
            stamp: state[2]
                .as_f64()
                .ok_or("Missing document timestamp")?
                .to_string(),
            loader: frame["loaderId"]
                .as_str()
                .ok_or("Missing page identity")?
                .into(),
        },
    })
}

pub fn act(
    transport: &mut impl Transport,
    target: &str,
    verb: Verb,
    approved: &Document,
) -> Result<String, String> {
    let context = current(transport, target)?;
    if &context.document != approved {
        return Err("The approved document changed".into());
    }
    let mut page = Page::new(transport, &context.url, context.id);
    // A fresh DevTools session has none of the overrides: give the tab its emulation back
    // before the action sees the page. A reset clears it itself.
    if !matches!(
        verb,
        Verb::Computer {
            input: cellix_wire::browser::computer::Input::Emulate { .. }
        }
    ) {
        page.apply()?;
    }
    let result = match verb {
        Verb::Console => {
            page.transport.console().begin(&context.frame);
            page.send("Runtime.enable", json!({}))?;
            page.transport.console().lines().join("\n")
        }
        Verb::Network => {
            let entries = page.evaluate(r#"
                    [...performance.getEntriesByType('navigation'), ...performance.getEntriesByType('resource')]
                    .filter(e => /^https?:/.test(e.name)).slice(-100)
                    .map(e => [e.initiatorType, new URL(e.name).pathname.slice(0,240),
                              e.responseStatus || '', Math.round(e.duration)+' ms'].join('  '))
                    .join('\n')"#.into())?;
            entries.as_str().ok_or("No network timings")?.to_owned()
        }
        Verb::Read => {
            let expression = format!(
                "({})({},{})",
                include_str!("read.js"),
                json!(verb),
                json!(page.url)
            );
            let reply = page.evaluate(expression)?;
            reply["output"]
                .as_str()
                .ok_or("No page response")?
                .to_owned()
        }

        Verb::Computer {
            input:
                cellix_wire::browser::computer::Input::Audit {
                    audit: cellix_wire::browser::computer::Audit::Failures,
                },
        } => page.failures_audit(&context.frame)?,

        _ => page.act(&verb)?,
    };
    use cellix_wire::browser::computer::Input;
    if !matches!(
        verb,
        Verb::Click { .. }
            | Verb::Computer {
                input: Input::Click { .. } | Input::Key { .. } | Input::Back | Input::Forward
            }
    ) && current(transport, target)?.document != context.document
    {
        return Err("The page changed before the operation finished".into());
    }
    Ok(result)
}
