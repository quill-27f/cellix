//! Only the workspace machine owns durable browser data. Windows for the
//! same destination share the in-memory state, just as their CEF tabs share
//! one request context. No profile contents go into Desktop settings.
use super::Browser;
use cellix_components::cdp::{Scope, SiteGrant};
use cellix_wire::profile::{Key, MAX_STATE, Reply, Request};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

/// This random installation secret is the only persistent input on the
/// Mac. Derive a distinct key for each destination, without saving a list.
fn installation(root: &Path) -> Option<Key> {
    use std::io::Write;
    let path = root.join("desktop-id");
    if !path.exists() {
        std::fs::create_dir_all(root).ok()?;
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).ok()?;
        let mut new = tempfile::NamedTempFile::new_in(root).ok()?;
        new.write_all(&bytes).ok()?;
        if let Err(e) = new.persist_noclobber(&path)
            && e.error.kind() != std::io::ErrorKind::AlreadyExists
        {
            return None;
        }
    }
    std::fs::read(path).ok()?.try_into().ok()
}

fn key(machine: &str) -> Option<Key> {
    #[cfg(any(test, feature = "visual"))]
    let root = {
        static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        DIR.get_or_init(|| tempfile::tempdir().unwrap())
            .path()
            .to_path_buf()
    };
    #[cfg(not(any(test, feature = "visual")))]
    let root = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")?
        .data_dir()
        .to_owned();
    Some(
        Sha256::new()
            .chain_update(installation(&root)?)
            .chain_update(machine)
            .finalize()
            .into(),
    )
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Snapshot {
    cookies: Vec<serde_json::Value>,
    storage: BTreeMap<String, serde_json::Value>,
    history: VecDeque<String>,
    grants: BTreeSet<PathBuf>,
}

#[derive(Default)]
struct Shared {
    data: Snapshot,
    revision: Option<Key>,
    changed: Option<Instant>,
    clearing: bool,
    writing: bool,
    epoch: u64,
    problem: Option<&'static str>,
}

impl Shared {
    fn dirty(&mut self) {
        self.changed.get_or_insert_with(Instant::now);
    }
}

thread_local! {
    static PROFILES: RefCell<BTreeMap<String, Weak<RefCell<Shared>>>> = const { RefCell::new(BTreeMap::new()) };
}

#[derive(PartialEq)]
enum Waiting {
    Load,
    Save,
    Clear,
}

pub(super) struct Remote {
    shared: Rc<RefCell<Shared>>,
    pub notice: String,
    waiting: Option<Waiting>,
    connected: bool,
    transfer: Transfer,
    epoch: u64,
    next_sample: Instant,
    error: Option<&'static str>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.disconnect();
    }
}

impl Remote {
    pub fn new(machine: &str) -> Self {
        let shared = PROFILES.with_borrow_mut(|profiles| {
            profiles.retain(|_, entry| entry.strong_count() > 0);
            let weak = profiles.entry(machine.into()).or_default();
            weak.upgrade().unwrap_or_else(|| {
                let shared = Rc::new(RefCell::new(Shared::default()));
                *weak = Rc::downgrade(&shared);
                shared
            })
        });
        let epoch = shared.borrow().epoch;
        Self {
            shared,
            notice: "Browsing data stays on the remote machine.".into(),
            waiting: None,
            connected: false,
            transfer: Transfer::default(),
            error: None,
            epoch,
            next_sample: Instant::now(),
        }
    }

    fn disconnect(&mut self) {
        self.connected = false;
        self.transfer = Transfer::default();
        if let Some(request @ (Waiting::Save | Waiting::Clear)) = self.waiting.take() {
            let mut s = self.shared.borrow_mut();
            s.writing = false;
            if request == Waiting::Clear {
                s.clearing = true;
            } else {
                s.dirty();
            }
        }
    }

    fn connect(&mut self, machine: &str, minor: u16) -> Option<Request> {
        self.disconnect();
        self.error = None;
        if minor < 12 {
            self.error =
                Some("Update the remote server to keep browser data. This session is temporary.");
            return None;
        }
        let Some(desktop) = key(machine) else {
            self.error = Some("Could not read the Desktop ID. This session is temporary.");
            return None;
        };
        self.waiting = Some(Waiting::Load);
        Some(Request::Load { desktop })
    }

    pub fn loading(&self) -> bool {
        self.waiting == Some(Waiting::Load)
    }

    pub fn status(&self) -> &str {
        if self.loading() {
            return "Loading browsing data from this machine…";
        }
        self.error
            .or(self.shared.borrow().problem)
            .map_or(&self.notice, |text| text)
    }

    pub fn allowed(&self, grant: &SiteGrant) -> bool {
        let s = self.shared.borrow();
        [Scope::Project, Scope::Profile]
            .into_iter()
            .filter_map(|scope| grant.key(scope))
            .any(|key| s.data.grants.contains(key))
    }

    pub fn grant(&self, grant: &SiteGrant, scope: Scope) -> Result<(), String> {
        let key = grant.key(scope).ok_or("Cannot approve this site")?;
        let mut s = self.shared.borrow_mut();
        if s.data.grants.insert(key.to_owned()) {
            s.dirty();
        }
        Ok(())
    }

    pub fn forget(&self) {
        let mut s = self.shared.borrow_mut();
        s.data.grants.clear();
        s.dirty();
    }

    pub fn visit(&self, url: &str) {
        if super::address(url).is_none() || url == "about:blank" {
            return;
        }
        let mut s = self.shared.borrow_mut();
        if s.data.history.front().is_some_and(|last| last == url) {
            return;
        }
        s.data.history.push_front(url.into());
        s.data.history.truncate(500);
        s.dirty();
    }

    pub fn clear(&self) {
        let mut s = self.shared.borrow_mut();
        s.data = Snapshot::default();
        s.epoch += 1;
        s.clearing = true;
        s.problem = None;
        s.changed = None;
    }

    pub fn reply(&mut self, reply: Reply) {
        let mut s = self.shared.borrow_mut();
        match (self.waiting.take(), reply) {
            (Some(Waiting::Load), Reply::Loaded { revision, state }) => {
                self.connected = true;
                if s.writing || s.clearing || s.revision == Some(revision) {
                    return;
                }
                if s.revision.is_some() && s.changed.is_some() {
                    if serde_json::to_vec(&s.data).ok().as_deref() != Some(&state) {
                        s.problem = Some(
                            "Remote data changed elsewhere. Reopen this workspace to reload it.",
                        );
                        return;
                    }
                    s.changed = None;
                } else if !state.is_empty() {
                    let Ok(data) = serde_json::from_slice::<Snapshot>(&state) else {
                        s.problem =
                            Some("Cannot read the remote browser profile. Saving is paused.");
                        return;
                    };
                    s.data = data;
                } else if s.revision.is_some() {
                    s.data = Snapshot::default();
                    s.epoch += 1;
                }
                s.problem = None;
                s.revision = Some(revision);
            }
            (Some(Waiting::Save), Reply::Saved { revision }) => {
                s.writing = false;
                s.revision = Some(revision);
            }
            (Some(Waiting::Clear), Reply::Cleared) => {
                s.writing = false;
                s.revision = Some(Sha256::digest([]).into());
            }
            (Some(Waiting::Save | Waiting::Clear), other) => {
                s.writing = false;
                s.problem = Some(if other == Reply::Conflict {
                    "Remote data changed elsewhere. Reopen this workspace to reload it."
                } else {
                    "Could not update remote browser data. Reconnect to retry."
                });
            }
            (Some(Waiting::Load), _) => {
                self.error =
                    Some("Could not load remote browsing data. This session is temporary.");
            }
            (None, _) => {}
        }
    }

    pub fn next(&mut self, closing: bool) -> Option<Request> {
        let mut s = self.shared.borrow_mut();
        if !self.connected || self.transfer.waiting || self.waiting.is_some() || s.writing {
            return None;
        }
        if std::mem::take(&mut s.clearing) {
            s.writing = true;
            self.waiting = Some(Waiting::Clear);
            return Some(Request::Clear);
        }
        if s.problem.is_some() || (!closing && s.changed?.elapsed() < Duration::from_millis(300)) {
            return None;
        }
        s.changed?;
        let previous = s.revision?;
        let Ok(state) = serde_json::to_vec(&s.data) else {
            return None;
        };
        if state.len() > MAX_STATE {
            s.problem = Some("Browser data exceeds 16 MiB. Remote saving is paused.");
            return None;
        }
        s.changed = None;
        s.writing = true;
        self.waiting = Some(Waiting::Save);
        Some(Request::Save { previous, state })
    }
}

impl Remote {
    pub fn restore(&self, web: &super::mac::Web) {
        let s = self.shared.borrow();
        if !s.data.cookies.is_empty() {
            web.act(
                "restore",
                &serde_json::json!({"cookies": &s.data.cookies}).to_string(),
            );
        }
    }

    pub fn seed(&self, web: &super::mac::Web, address: &str, target: &str) {
        if let Ok(origin) = cellix_wire::browser::site(address)
            && let Some(data) = self.shared.borrow().data.storage.get(&origin)
        {
            web.seed(target, data);
        }
    }

    fn cookies(
        &self,
        web: &super::mac::Web,
        closing: bool,
        tunnel: Option<&super::forward::Tunnel>,
    ) {
        let Some(sample) = web.cookies(closing) else {
            return;
        };
        let cookies = sample.cookies;
        let mut s = self.shared.borrow_mut();
        if self.epoch != s.epoch {
            return;
        }
        if let Some(record) = sample.storage {
            let url = tunnel.map_or_else(|| record.url.clone(), |t| t.original(&record.url));
            if let Ok(origin) = cellix_wire::browser::site(&url)
                && s.data.storage.get(&origin) != Some(&record.data)
            {
                if record.data["local"] == serde_json::json!([])
                    && record.data["databases"] == serde_json::json!([])
                {
                    if s.data.storage.remove(&origin).is_some() {
                        s.dirty();
                    }
                } else {
                    s.data.storage.insert(origin, record.data);
                    s.dirty();
                }
            }
        }
        if s.data.cookies != cookies {
            s.data.cookies = cookies;
            s.dirty();
        }
    }
}

impl Browser {
    pub(crate) fn load_profile(&mut self, minor: u16) -> Option<Request> {
        self.remote.as_mut()?.connect(&self.profile, minor)
    }

    pub(crate) fn profile_reply(&mut self, reply: Reply) {
        if self.transfer_reply(&reply) {
            return;
        }
        if let Some(remote) = &mut self.remote {
            remote.reply(reply);
            self.recheck_approval();
        }
    }

    pub(crate) fn checkpoint(&self, closing: bool) {
        let Some(remote) = &self.remote else { return };
        // Site storage is per origin. A background tab can finish signing
        // in without the user ever switching to it. Sample the front last.
        for page in self.others.iter().chain([&self.page]) {
            if let Some(web) = &page.web {
                remote.cookies(web, closing, self.ssh.as_ref());
            }
        }
    }

    pub(super) fn checkpoint_tab(&self, index: usize) {
        if let Some(remote) = &self.remote
            && let Some(web) = self.pages().nth(index).and_then(|p| p.web.as_ref())
        {
            remote.cookies(web, true, self.ssh.as_ref());
        }
    }

    pub(crate) fn sync_profile(&mut self, ctx: Option<&egui::Context>) -> Option<Request> {
        let remote = self.remote.as_mut()?;
        let epoch = remote.shared.borrow().epoch;
        if remote.epoch != epoch {
            remote.epoch = epoch;
            self.interrupt("Browsing data cleared");
            self.page = super::Page::default();
            self.others.clear();
            self.index = 0;
            self.open = false;
            self.options = false;
            if let Some(ssh) = &mut self.ssh {
                ssh.close();
            }
        }
        let remote = self.remote.as_mut()?;
        let has_tab = self.page.web.is_some() || !self.others.is_empty();
        if let Some(ctx) = ctx {
            let now = Instant::now();
            let interval = Duration::from_millis(400);
            if has_tab || remote.shared.borrow().changed.is_some() {
                ctx.request_repaint_after(interval);
            }
            if has_tab && now >= remote.next_sample {
                remote.next_sample = now + interval;
                self.checkpoint(false);
            }
        }
        self.remote
            .as_mut()?
            .next(ctx.is_none())
            .or_else(|| self.transfer_request(ctx?))
    }

    pub(crate) fn saving_profile(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| {
            r.transfer.waiting || matches!(r.waiting, Some(Waiting::Save | Waiting::Clear))
        })
    }
}

#[cfg(test)]
pub(crate) fn check_restore() {
    let home = tempfile::tempdir().unwrap();
    let first = installation(home.path()).unwrap();
    assert_eq!(installation(home.path()), Some(first));
    let other = tempfile::tempdir().unwrap();
    assert_ne!(installation(other.path()), Some(first));
    let machine = "profile-test";
    let mut profile = Remote::new(machine);
    let load = profile.connect(machine, 12).unwrap();
    assert!(matches!(load, Request::Load { .. }));
    let site = "http://localhost:3000";
    let grant = SiteGrant::new(Some(Path::new("")), Path::new("/work"), site);
    let other = SiteGrant::new(Some(Path::new("")), Path::new("/other"), site);
    assert!(profile.loading());
    profile.reply(Reply::Loaded {
        revision: [0; 32],
        state: Vec::new(),
    });
    profile.grant(&grant, Scope::Project).unwrap();
    profile.visit("http://localhost:3000/login");
    profile
        .shared
        .borrow_mut()
        .data
        .cookies
        .push(serde_json::json!({"session":true,"name":"auth","value":"sensitive"}));
    assert!(profile.next(false).is_none());
    let Some(Request::Save { state, .. }) = profile.next(true) else {
        panic!("no snapshot")
    };
    profile.reply(Reply::Saved { revision: [1; 32] });
    drop(profile);
    let mut again = Remote::new(machine);
    assert_eq!(again.connect(machine, 12), Some(load));
    again.reply(Reply::Loaded {
        revision: [1; 32],
        state,
    });
    assert!(again.allowed(&grant));
    assert!(!again.allowed(&other));
    assert_eq!(
        again.shared.borrow().data.history[0],
        "http://localhost:3000/login"
    );
    assert_eq!(again.shared.borrow().data.cookies[0]["value"], "sensitive");
    let another = Remote::new(machine);
    another.clear();
    assert!(!again.allowed(&grant));
    assert_eq!(again.next(false), Some(Request::Clear));
    again.reply(Reply::Cleared);
    assert!(another.shared.borrow().data.cookies.is_empty());
    assert!(another.shared.borrow().data.history.is_empty());
    let mut old = Remote::new("other");
    assert!(old.connect("other", 11).is_none());
    assert!(old.status().contains("temporary"));
    assert!(old.next(true).is_none());
}
#[derive(Default)]
struct Transfer {
    tab: u64,
    waiting: bool,
    cancel: bool,
}

impl Browser {
    fn transfer_reply(&mut self, reply: &Reply) -> bool {
        let Some(remote) = &mut self.remote else {
            return false;
        };
        if !remote.transfer.waiting {
            return false;
        }
        let tab = remote.transfer.tab;
        remote.transfer.waiting = false;
        match reply {
            Reply::Continue => {}
            Reply::Failed => remote.transfer.cancel = true,
            _ => remote.transfer = Transfer::default(),
        }
        if let Some(web) = self
            .pages()
            .find(|p| p.id == tab)
            .and_then(|p| p.web.as_ref())
        {
            match reply {
                Reply::Continue => web.act("download-next", ""),
                Reply::Downloaded => web.act(
                    "download-finish",
                    "Saved to Downloads on the remote machine",
                ),
                _ => web.act(
                    "download-finish",
                    "Could not save on the remote machine. Check for an existing file.",
                ),
            }
        }
        true
    }

    fn transfer_request(&mut self, ctx: &egui::Context) -> Option<Request> {
        let remote = self.remote.as_ref()?;
        if !remote.connected || remote.waiting.is_some() || remote.transfer.waiting {
            return None;
        }
        let id = remote.transfer.tab;
        let (tab, request) = if id != 0 {
            ctx.request_repaint_after(Duration::from_millis(12));
            if let Some(web) = self
                .pages()
                .find(|p| p.id == id)
                .and_then(|p| p.web.as_ref())
                && !remote.transfer.cancel
            {
                (id, web.transfer()?)
            } else {
                (id, Request::Cancel)
            }
        } else {
            self.pages()
                .find_map(|p| Some((p.id, p.web.as_ref()?.transfer()?)))?
        };
        let remote = self.remote.as_mut()?;
        remote.transfer.tab = tab;
        remote.transfer.waiting = true;
        Some(request)
    }
}
