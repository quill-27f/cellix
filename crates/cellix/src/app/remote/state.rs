//! Remote document reads belong to the window that asked. The worker updates
//! the shared document, while only its requester is invited to open a tab.
use cellix_wire::comments::ReviewAction;
use cellix_wire::state::{Button, Question};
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

    /// Confirm the same document, server and saved words just before a post.
    /// Only a press on a card or a confirmed batch may call this.
    pub(in crate::app) fn state_post_comment(
        &mut self,
        id: u32,
        doc: &Doc,
        reply: Option<usize>,
    ) -> Result<(), String> {
        let stale = "The doc or draft changed. Check it before posting";
        if self.remote_tab(doc.id).as_ref() != Some(doc) {
            return Err(stale.into());
        }
        let path = self
            .editors
            .iter()
            .find(|e| e.object == doc.id)
            .and_then(|e| e.buffer.path())
            .ok_or(stale)?;
        let file = self.relative(path);
        let thread = self
            .threads
            .iter()
            .find(|t| t.id == id && t.file == file)
            .ok_or(stale)?;
        let remote = match reply {
            None if thread.author.is_empty() => thread.remote.as_ref(),
            Some(n) => {
                if !thread.remote.as_ref().is_some_and(|r| !r.id.is_empty()) {
                    return Err("Post the comment first: a reply goes under it in the doc".into());
                }
                thread
                    .replies
                    .get(n)
                    .filter(|r| r.author == cellix_review::YOU)
                    .and_then(|r| r.remote.as_ref())
            }
            _ => None,
        }
        .ok_or(stale)?;
        if remote.fixed() || self.threads_unsaved.borrow().is_some() {
            return Err(stale.into());
        }
        if self.remote_program().is_none() {
            return Err("Posting to a remote doc needs Claude Code installed here".into());
        }
        if !self.remote_servers().contains(&doc.server) {
            return Err(format!(
                "Claude Code no longer has the MCP server {}",
                doc.server
            ));
        }
        self.post_remote(id, reply);
        Ok(())
    }

    pub(crate) fn state_remote_linked(&self, file: &str) -> bool {
        crate::threads::Docs::has_link(&self.remote, file)
    }

    fn review_file(&self, document: &Doc) -> Result<String, String> {
        if self.remote_tab(document.id).as_ref() != Some(document) {
            return Err("The doc changed. Check it again".into());
        }
        let path = self
            .editors
            .iter()
            .find(|e| e.object == document.id)
            .and_then(|e| e.buffer.path())
            .ok_or("The doc has closed")?;
        Ok(self.relative(path))
    }

    pub(crate) fn state_review_question(
        &self,
        document: &Doc,
        action: &ReviewAction,
    ) -> Result<Question, String> {
        let file = self.review_file(document)?;
        if self.threads_unsaved.borrow().is_some() {
            return Err("Save the comments before continuing".into());
        }
        let (title, detail, label) = match action {
            ReviewAction::PostAll(ids) => {
                let mut eligible: std::collections::HashSet<_> = self
                    .threads
                    .iter()
                    .filter(|t| t.file == file && t.unposted() && !t.resolved)
                    .map(|t| t.id)
                    .collect();
                if self.checks.bulk.is_some()
                    || ids.is_empty()
                    || ids.iter().any(|id| !eligible.remove(id))
                {
                    return Err("The listed drafts changed. Check them again".into());
                }
                if self.remote_program().is_none()
                    || !self.remote_servers().contains(&document.server)
                {
                    return Err("Check Claude Code and the document server before posting".into());
                }
                let (title, detail) = Self::post_all_words(ids.len());
                (title, detail, "Post")
            }
            ReviewAction::End => {
                let slug = doc::slug_of(&file).ok_or("The doc has closed")?;
                if self.remote.reading.as_ref().is_some_and(|r| r.slug == slug)
                    || self.remote.posts.iter().any(|p| {
                        self.threads
                            .iter()
                            .any(|t| t.id == p.thread && t.file == file)
                    })
                {
                    return Err("Wait for the doc to finish reading or posting".into());
                }
                (
                    "End this review?".into(),
                    self.end_review_detail(slug),
                    "End Review",
                )
            }
        };
        Ok(Question {
            id: crate::editor::next_object(),
            title,
            detail,
            buttons: vec![
                Button {
                    label: label.into(),
                    destructive: true,
                    waits: true,
                },
                Button {
                    label: "Cancel".into(),
                    destructive: false,
                    waits: false,
                },
            ],
            default: Some(1),
            cancel: Some(1),
        })
    }

    pub(crate) fn state_confirm_review(
        &mut self,
        document: Doc,
        action: ReviewAction,
    ) -> Result<(), String> {
        self.state_review_question(&document, &action)?;
        match action {
            ReviewAction::PostAll(ids) => self.post_listed_drafts(document, ids),
            ReviewAction::End => {
                let file = self.review_file(&document)?;
                let slug = doc::slug_of(&file).ok_or("The doc has closed")?;
                self.end_review(slug);
            }
        }
        Ok(())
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
