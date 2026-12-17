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

pub(crate) const RETRY: &str =
    "Browser data is in memory. Desktop will retry when this machine reconnects.";

type Original = Box<dyn Fn(&str) -> String>;
struct Retiring {
    web: Rc<super::mac::Web>,
    original: Option<Original>,
    started: Instant,
    captured: bool,
    sample: Option<super::mac::Sample>,
}

#[derive(Default)]
struct Shared {
    retiring: Vec<Retiring>,
    data: Snapshot,
    revision: Option<Key>,
    changed: Option<Instant>,
    clearing: bool,
    writing: bool,
    // If the connection breaks after rename, but before Saved, a later
    // edit still descends from the write we sent.
    attempted: Option<Key>,
    epoch: u64,
    problem: Option<&'static str>,
}

impl Shared {
    fn pending(&self) -> bool {
        self.changed.is_some() || self.writing || self.clearing || !self.retiring.is_empty()
    }

    fn release_saved(&mut self) {
        if self.changed.is_none() && !self.writing && !self.clearing {
            self.retiring.retain(|p| !p.captured);
        }
    }

    fn dirty(&mut self) {
        self.changed.get_or_insert_with(Instant::now);
    }
}

thread_local! {
    // When the last workspace disappears, retain only unsaved profiles.
    // The map never leaves this process. A reconnect takes back ownership.
    static UNSAVED: RefCell<BTreeMap<String, Rc<RefCell<Shared>>>> = const { RefCell::new(BTreeMap::new()) };
    static PROFILES: RefCell<BTreeMap<String, Weak<RefCell<Shared>>>> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn poll_offline(ctx: &egui::Context) {
    UNSAVED.with_borrow_mut(|profiles| {
        profiles.retain(|_, state| {
            let mut s = state.borrow_mut();
            Remote::collect(&mut s, ctx);
            s.pending()
        });
    });
}

pub(crate) fn offline_changes() -> bool {
    UNSAVED.with_borrow(|profiles| !profiles.is_empty())
}

pub(crate) fn shutdown() {
    UNSAVED.with_borrow_mut(|profiles| profiles.clear());
}

#[derive(PartialEq)]
enum Waiting {
    Load,
    Save,
    Clear,
}

pub(super) struct Remote {
    machine: String,
    shared: Rc<RefCell<Shared>>,
    pub notice: String,
    waiting: Option<Waiting>,
    connected: bool,
    draining: bool,
    transfer: Transfer,
    epoch: u64,
    next_sample: Instant,
    error: Option<&'static str>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.disconnect();
        if Rc::strong_count(&self.shared) == 1
            && self.shared.borrow().revision.is_some()
            && self.shared.borrow().pending()
        {
            UNSAVED.with_borrow_mut(|profiles| {
                profiles.insert(self.machine.clone(), self.shared.clone());
            });
        }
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
        UNSAVED.with_borrow_mut(|profiles| profiles.remove(machine));
        let epoch = shared.borrow().epoch;
        Self {
            machine: machine.into(),
            shared,
            notice: "Browsing data stays on the remote machine.".into(),
            waiting: None,
            connected: false,
            draining: false,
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
            || self
                .shared
                .borrow()
                .retiring
                .iter()
                .any(|tab| !tab.captured)
    }

    pub fn status(&self) -> &str {
        if self.waiting == Some(Waiting::Load) {
            return "Loading browsing data from this machine…";
        }
        if self.shared.borrow().problem.is_none()
            && self
                .shared
                .borrow()
                .retiring
                .iter()
                .any(|page| page.started.elapsed() >= Duration::from_millis(500))
        {
            return "Saving browser data…";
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
        s.retiring.clear();
        s.attempted = None;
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
                if s.problem == Some(RETRY) {
                    s.problem = None;
                }
                if s.writing || s.clearing || s.revision == Some(revision) {
                    return;
                }
                if s.attempted.take() == Some(revision) {
                    s.revision = Some(revision);
                    if serde_json::to_vec(&s.data).ok().as_deref() == Some(&state) {
                        s.changed = None;
                    }
                    s.release_saved();
                    return;
                }
                if s.revision.is_some() && (s.changed.is_some() || !s.retiring.is_empty()) {
                    if serde_json::to_vec(&s.data).ok().as_deref() != Some(&state) {
                        s.problem = Some(
                            "Remote browser data changed elsewhere. Saving is paused to protect both copies.",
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
                s.release_saved();
            }
            (Some(Waiting::Save), Reply::Saved { revision }) => {
                s.writing = false;
                s.attempted = None;
                s.revision = Some(revision);
                s.release_saved();
            }
            (Some(Waiting::Clear), Reply::Cleared) => {
                s.writing = false;
                s.revision = Some(Sha256::digest([]).into());
            }
            (Some(request @ (Waiting::Save | Waiting::Clear)), other) => {
                s.writing = false;
                if request == Waiting::Clear {
                    s.clearing = true;
                } else {
                    s.dirty();
                }
                s.problem = Some(if other == Reply::Conflict {
                    "Remote browser data changed elsewhere. Saving is paused to protect both copies."
                } else {
                    RETRY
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
        if s.problem == Some(RETRY) {
            return None;
        }
        if std::mem::take(&mut s.clearing) {
            s.writing = true;
            self.waiting = Some(Waiting::Clear);
            return Some(Request::Clear);
        }
        if s.problem.is_some()
            || s.retiring.iter().any(|tab| !tab.captured)
            || (!closing
                && s.retiring.is_empty()
                && s.changed?.elapsed() < Duration::from_millis(300))
        {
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
        s.attempted = Some(Sha256::digest(&state).into());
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

    fn retire(&self, web: &Rc<super::mac::Web>, tunnel: Option<&super::forward::Tunnel>) {
        let mut s = self.shared.borrow_mut();
        if self.epoch != s.epoch
            || s.revision.is_none()
            || s.retiring.iter().any(|tab| Rc::ptr_eq(&tab.web, web))
            || !web.begin_save()
        {
            return;
        }
        // The UI can drop the tab and close its tunnels immediately.
        // Keep only the mapping needed to name the original storage origin.
        s.retiring.push(Retiring {
            web: web.clone(),
            original: tunnel.map(|t| Box::new(t.origin_map()) as Original),
            started: Instant::now(),
            captured: false,
            sample: None,
        });
    }

    fn poll_retiring(&self, ctx: &egui::Context) {
        let mut s = self.shared.borrow_mut();
        if self.epoch == s.epoch {
            Self::collect(&mut s, ctx);
        }
    }

    fn collect(s: &mut Shared, ctx: &egui::Context) {
        if s.retiring.is_empty() {
            return;
        }
        // Start all reads concurrently, but apply the front page last.
        // Poll once per frame. Never nest the AppKit run loop inside Drop.
        for tab in s.retiring.iter_mut().filter(|tab| !tab.captured) {
            if tab.sample.is_none() {
                tab.sample = tab.web.cookies(true);
            }
        }
        for i in 0..s.retiring.len() {
            let tab = &mut s.retiring[i];
            if tab.captured {
                continue;
            }
            let Some(mut sample) = tab.sample.take() else {
                let delay = if tab.started.elapsed() < Duration::from_secs(3) {
                    16
                } else {
                    400
                };
                ctx.request_repaint_after(Duration::from_millis(delay));
                return;
            };
            if let (Some(record), Some(original)) = (&mut sample.storage, &tab.original) {
                record.url = original(&record.url);
            }
            tab.captured = true;
            Self::merge(s, sample);
        }
        s.release_saved();
    }

    fn sample(&self, web: &super::mac::Web, tunnel: Option<&super::forward::Tunnel>) {
        let mut s = self.shared.borrow_mut();
        if self.epoch != s.epoch || s.retiring.iter().any(|tab| !tab.captured) {
            return;
        }
        let Some(mut sample) = web.cookies(false) else {
            return;
        };
        if let (Some(record), Some(t)) = (&mut sample.storage, tunnel) {
            record.url = t.original(&record.url);
        }
        Self::merge(&mut s, sample);
    }

    fn merge(s: &mut Shared, sample: super::mac::Sample) {
        let cookies = sample.cookies;
        if let Some(record) = sample.storage
            && let Ok(origin) = cellix_wire::browser::site(&record.url)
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
        if s.data.cookies != cookies {
            s.data.cookies = cookies;
            s.dirty();
        }
    }
}

impl Browser {
    #[cfg(any(test, feature = "visual"))]
    pub(crate) fn pending_save_fixture(&mut self, machine: &str) {
        self.profile = machine.into();
        self.use_remote_profile(machine);
        self.load_profile(12).unwrap();
        self.profile_reply(Reply::Loaded {
            revision: [4; 32],
            state: vec![],
        });
        self.remote
            .as_ref()
            .unwrap()
            .visit("https://example.test/last");
    }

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

    pub(crate) fn draining(&mut self, closing: bool) {
        let Some(remote) = &mut self.remote else {
            return;
        };
        if remote.draining != closing {
            remote.draining = closing;
            if closing {
                self.checkpoint(true);
            }
        }
    }

    // A close can still be cancelled until the editor answers. Only
    // retire its listeners when the actual view or connection goes away.
    pub(crate) fn detach_profile(&mut self) {
        if self.remote.is_none() {
            return;
        }
        self.draining(true);
        for page in self.pages() {
            if let Some(web) = &page.web {
                web.act("retire", "");
            }
        }
    }

    fn checkpoint(&self, closing: bool) {
        let Some(remote) = &self.remote else { return };
        // Site storage is per origin. A background tab can finish signing
        // in without the user ever switching to it. Sample the front last.
        for page in self.others.iter().chain([&self.page]) {
            if let Some(web) = &page.web {
                if closing {
                    remote.retire(web, self.ssh.as_ref());
                } else {
                    remote.sample(web, self.ssh.as_ref());
                }
            }
        }
    }

    pub(super) fn checkpoint_tab(&self, index: usize) {
        if let Some(remote) = &self.remote
            && let Some(web) = self.pages().nth(index).and_then(|p| p.web.as_ref())
        {
            remote.retire(web, self.ssh.as_ref());
            web.act("retire", "");
        }
    }

    pub(crate) fn sync_profile(&mut self, ctx: &egui::Context) -> Option<Request> {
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
        remote.poll_retiring(ctx);
        {
            let now = Instant::now();
            let interval = Duration::from_millis(400);
            if has_tab || remote.shared.borrow().changed.is_some() {
                ctx.request_repaint_after(interval);
            }
            if has_tab && !remote.draining && now >= remote.next_sample {
                remote.next_sample = now + interval;
                self.checkpoint(false);
            }
        }
        let remote = self.remote.as_mut()?;
        remote
            .next(remote.draining)
            .or_else(|| self.transfer_request(ctx))
    }

    pub(crate) fn saving_profile(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| {
            let s = r.shared.borrow();
            s.revision.is_some() && s.pending()
        })
    }

    pub(crate) fn profile_disconnected(&mut self, ctx: &egui::Context) {
        if let Some(remote) = &mut self.remote {
            remote.disconnect();
            remote.poll_retiring(ctx);
        }
    }
}

#[cfg(test)]
pub(crate) fn check_reconnect() {
    let name = "offline-workspace";
    let connect = |revision, state| {
        let mut r = Remote::new(name);
        r.connect(name, 12).unwrap();
        r.reply(Reply::Loaded { revision, state });
        r
    };
    let mut r = connect([1; 32], vec![]);
    r.visit("https://example.test/one");
    let Some(Request::Save { state: first, .. }) = r.next(true) else {
        panic!("no write")
    };
    r.reply(Reply::Failed);
    assert_eq!(r.status(), RETRY);
    assert!(r.next(true).is_none());
    drop(r);
    assert!(offline_changes());
    assert!(
        Remote::new("unrelated")
            .shared
            .borrow()
            .data
            .history
            .is_empty()
    );

    let mut retry = connect([1; 32], vec![]);
    assert!(!offline_changes());
    assert_eq!(
        retry.next(true),
        Some(Request::Save {
            previous: [1; 32],
            state: first.clone()
        })
    );
    // No acknowledgement. The remote persisted that version anyway.
    retry.visit("https://example.test/two");
    drop(retry);
    let revision = Sha256::digest(&first).into();
    let mut last = connect(revision, first);
    let Some(Request::Save { previous, state }) = last.next(true) else {
        panic!("no retry")
    };
    assert_eq!(previous, revision);
    assert_eq!(
        serde_json::from_slice::<Snapshot>(&state)
            .unwrap()
            .history
            .len(),
        2
    );
    last.reply(Reply::Saved { revision: [2; 32] });
    drop(last);
    assert!(!offline_changes());

    let mut clean = connect([2; 32], vec![]);
    clean.clear();
    assert_eq!(clean.next(true), Some(Request::Clear));
    drop(clean);
    let mut again = connect([2; 32], vec![]);
    assert_eq!(again.next(true), Some(Request::Clear));
    again.reply(Reply::Cleared);
    drop(again);
    assert!(!offline_changes());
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
