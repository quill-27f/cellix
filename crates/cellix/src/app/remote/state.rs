//! Remote document reads belong to the window that asked. The worker updates
//! the shared document, while only its requester is invited to open a tab.
use std::sync::{Arc, OnceLock};

use cellix_wire::remote::{Doc, Docs, Press, Read, Stage};

use super::{App, doc};

pub(super) type ResultSlot = Arc<OnceLock<Stage>>;

#[derive(Debug)]
pub(crate) struct RemoteRead {
    serial: u64,
    waiting: Option<(Option<String>, Vec<String>)>,
    result: ResultSlot,
}

impl RemoteRead {
    fn status(&self) -> Read {
        let stage = match &self.waiting {
            Some((_, choices)) => Stage::Pick(choices.clone()),
            None => self.result.get().cloned().unwrap_or(Stage::Reading),
        };
        Read {
            serial: self.serial,
            stage,
        }
    }
}

impl App {
    fn remote_tab(&self, id: u64) -> Option<Doc> {
        let path = self
            .editors
            .iter()
            .find(|e| e.object == id)?
            .buffer
            .path()?;
        let meta = self.remote_meta_of(path)?;
        Some(Doc {
            id,
            version: meta.version.clone(),
            synced: meta.synced,
            server: meta.server.clone(),
            others: meta.others as u32,
        })
    }

    pub(crate) fn state_remote_docs(
        &self,
        tabs: &[cellix_wire::state::Tab],
        read: Option<&RemoteRead>,
    ) -> Option<Docs> {
        let tabs: Vec<_> = tabs
            .iter()
            .filter(|t| t.remote)
            .filter_map(|t| self.remote_tab(t.id))
            .collect();
        (!tabs.is_empty() || read.is_some()).then(|| Docs {
            tabs,
            read: read.map(RemoteRead::status),
        })
    }

    pub(crate) fn state_remote_press(
        &mut self,
        serial: u64,
        press: Press,
        sent: Option<&Docs>,
        slot: &mut Option<RemoteRead>,
    ) -> Result<(), String> {
        let mut next = RemoteRead {
            serial,
            waiting: None,
            result: ResultSlot::default(),
        };
        let mut link = None;
        let mut preferred = None;
        let sync = matches!(press, Press::Sync(_));
        match &press {
            Press::Sync(id) | Press::Browser(id) => {
                let shown = sent.and_then(|s| s.tabs.iter().find(|t| t.id == *id));
                if shown.is_none() || shown != self.remote_tab(*id).as_ref() {
                    return Err("The doc changed. Check it and try again".into());
                }
                let path = self
                    .editors
                    .iter()
                    .find(|e| e.object == *id)
                    .and_then(|e| e.buffer.path())
                    .ok_or("The doc has closed")?;
                let file = self.relative(path);
                let slug = doc::slug_of(&file).ok_or("The doc has closed")?;
                if !sync {
                    self.open_remote_in_browser(Some(slug));
                    return Ok(());
                }
                let meta = &self.remote.docs[slug];
                preferred = Some(meta.server.clone());
                link = Some(meta.link.clone());
            }
            Press::Read(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err("Paste the doc's link to review it".into());
                }
                if trimmed.len() > 8192 || trimmed.chars().any(char::is_control) {
                    return Err("Use a single line for the doc's link".into());
                }
                let meta = self.remote.docs.get(&doc::slug(trimmed));
                preferred = meta.map(|m| m.server.clone());
                link = Some(trimmed.to_string());
            }
            Press::Through { .. } | Press::Choose => {}
        }
        if self.remote.reading.is_some() {
            return Err("A doc is being read already. Wait for it, then try again".into());
        }
        let servers = self.remote_servers();
        let server = if let Press::Through { request, server } = press {
            let (waiting, _) = slot
                .as_ref()
                .filter(|r| r.serial == request)
                .and_then(|r| r.waiting.as_ref())
                .filter(|(_, offered)| offered.contains(&server) && servers.contains(&server))
                .ok_or("The server list changed. Choose again")?;
            self.remember_remote_server(&server);
            let Some(waiting) = waiting else {
                let _ = next.result.set(Stage::Done {
                    open: None,
                    notice: format!("Remote docs are read through {server}"),
                });
                *slot = Some(next);
                return Ok(());
            };
            link = Some(waiting.clone());
            server
        } else if let Some(server) =
            preferred
                .as_ref()
                .filter(|s| servers.contains(s))
                .or_else(|| {
                    self.settings
                        .remote_docs_mcp
                        .as_ref()
                        .filter(|s| link.is_some() && servers.contains(s))
                })
        {
            server.clone()
        } else {
            if let Some(server) = preferred {
                return Err(format!("Claude Code no longer has the MCP server {server}"));
            }
            if servers.is_empty() {
                return Err("Claude Code has no MCP servers set up here. Add your doc tool's (claude mcp add), then review again".into());
            }
            next.waiting = Some((link, servers));
            *slot = Some(next);
            return Ok(());
        };
        let link = link.ok_or("Paste the doc's link to review it")?;
        self.start_reading(&link, &server, sync);
        let reading = self
            .remote
            .reading
            .as_mut()
            .ok_or("Reviewing a remote doc needs Claude Code installed here")?;
        reading.result = Some(next.result.clone());
        *slot = Some(next);
        Ok(())
    }
}
