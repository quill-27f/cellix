//! Site consent lives in the same window and profile as the page. A task
//! never follows a change of tab, connection or document.
use super::{Browser, State, controls::*, mac};
use cellix_components::cdp::{Scope, SiteGrant};
use cellix_wire::{
    WireCommand,
    browser::{Action, Task, Verb, site},
};
use egui::{Rect, Ui, vec2};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub(super) struct Answer {
    pub(super) id: u64,
    pub(super) output: String,
    pub(super) error: String,
}

impl Answer {
    pub(super) fn new(id: u64, result: Result<String, String>) -> Self {
        match result {
            Ok(output) => Self {
                id,
                output,
                error: String::new(),
            },
            Err(error) => Self {
                id,
                output: String::new(),
                error,
            },
        }
    }
}

#[derive(PartialEq)]
enum Stage {
    Ask,
    Ready,
    Loading,
    Script,
}

pub(super) struct Pending {
    task: Task,
    tab: u64,
    origin: String,
    generation: u64,
    deadline: Instant,
    stage: Stage,
    once: bool,
}

fn profile_dir(profile: &str) -> Option<std::path::PathBuf> {
    #[cfg(any(test, feature = "visual"))]
    let base = {
        static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        DIR.get_or_init(|| tempfile::tempdir().unwrap())
            .path()
            .to_owned()
    };
    #[cfg(not(any(test, feature = "visual")))]
    let base = directories::ProjectDirs::from("dev", "Cellix", "Cellix Desktop")?
        .config_dir()
        .join("browser-approval");
    Some(base.join(format!("{:x}", Sha256::digest(profile.as_bytes()))))
}

impl Browser {
    pub(crate) fn bind_project(&mut self, folder: &str) {
        let project = if folder.contains(char::REPLACEMENT_CHARACTER) {
            ""
        } else {
            folder
        };
        if self.project != std::path::Path::new(project) {
            if !self.project.as_os_str().is_empty() {
                self.reset_actions();
                for page in self.others.iter_mut().chain([&mut self.page]) {
                    page.once = None;
                }
            }
            self.project = project.into();
        }
    }

    fn grant(&self, origin: &str) -> SiteGrant {
        let dir = if self.remote.is_some() {
            Some(std::path::PathBuf::new())
        } else {
            profile_dir(&self.profile)
        };
        SiteGrant::new(dir.as_deref(), &self.project, origin)
    }

    #[cfg(feature = "visual")]
    pub(crate) fn fixture(&self, port: u16) {
        self.save_grant(&format!("http://127.0.0.1:{port}"), Scope::Profile)
            .unwrap();
    }

    fn permitted(&self, origin: &str) -> bool {
        let grant = self.grant(origin);
        match &self.remote {
            Some(profile) => profile.allowed(&grant),
            None => grant.allowed(),
        }
    }

    fn save_grant(&self, origin: &str, scope: Scope) -> Result<(), String> {
        let grant = self.grant(origin);
        match &self.remote {
            Some(profile) => profile.grant(&grant, scope),
            None => grant.save(scope),
        }
    }

    pub(super) fn recheck_approval(&mut self) {
        if let Some(p) = &self.pending
            && p.stage == Stage::Ask
            && self.permitted(&p.origin)
        {
            self.pending.as_mut().unwrap().stage = Stage::Ready;
        }
    }

    pub(super) fn forget_grants(&mut self) {
        self.interrupt("Browser permissions were reset");
        for page in self.others.iter_mut().chain([&mut self.page]) {
            page.once = None;
        }
        if let Some(profile) = &self.remote {
            profile.forget();
            self.note = "Site approvals cleared".into();
            return;
        }
        let ok = profile_dir(&self.profile).is_some_and(|dir| match std::fs::remove_dir_all(dir) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        });
        self.note = if ok {
            "Site approvals cleared"
        } else {
            "Could not clear site approvals"
        }
        .into();
    }

    pub(crate) fn start(&mut self, task: Task) -> Option<WireCommand> {
        let id = task.id;
        self.begin(task)
            .map(|result| WireCommand::BrowserAnswer { id, result })
    }

    fn begin(&mut self, task: Task) -> Option<Result<String, String>> {
        let error = |s: &str| Some(Err(s.into()));
        if self.taken {
            return error("The person took over the browser");
        }
        if self.pending.is_some() {
            return error("Another request is waiting");
        }
        if let Err(why) = task.action.validate() {
            return error(why);
        }
        if task.action.verb == Verb::Tabs {
            // A list needs identifiers, never the addresses or titles of
            // personal pages the agent has no permission to read.
            let tabs: Vec<_> = self
                .pages()
                .filter(|p| p.id != 0)
                .map(|p| {
                    let mut row = serde_json::json!({"id":p.id,"active":p.id==self.id});
                    if let Ok(origin) = site(&p.url)
                        && (self.permitted(&origin) || p.once.as_deref() == Some(&origin))
                    {
                        row["site"] = origin.into();
                    }
                    row
                })
                .collect();
            return Some(Ok(serde_json::json!(tabs).to_string()));
        }
        let opening = matches!(task.action.verb, Verb::Open { .. });
        if opening {
            self.new_tab();
        } else {
            let id = task.action.tab.unwrap_or(self.id);
            let index = self.pages().position(|p| p.id == id && id != 0);
            let Some(index) = index else {
                return error("Choose an existing tab from cellix browser tabs");
            };
            self.select(index);
        }
        let target = task.action.verb.destination();
        let origin = match site(target.unwrap_or(&self.url)) {
            Ok(origin) => origin,
            Err(why) => return error(why),
        };
        if !opening && (self.composing || self.editing || self.requested.is_some()) {
            return error("The person is editing or loading this tab");
        }
        self.open = true;
        self.focus_address = false;
        self.driver = Some(task.driver.clone());
        self.activity.clear();
        self.note.clear();
        // An allow-once applies only to the current document. A navigation
        // needs a new grant even when it stays within that same origin.
        let allowed =
            self.permitted(&origin) || (target.is_none() && self.once.as_ref() == Some(&origin));
        if let Some(url) = target {
            self.failed = false;
            if opening {
                self.address = url.to_owned();
            }
            self.requested = Some(url.to_owned());
        }
        self.pending = Some(Pending {
            task,
            tab: self.id,
            origin,
            generation: self.generation,
            deadline: Instant::now() + Duration::from_secs(45),
            stage: if allowed { Stage::Ready } else { Stage::Ask },
            once: false,
        });
        None
    }

    pub(super) fn legacy_open(&mut self, url: String, driver: String) {
        if let Some(Err(why)) = self.begin(Task {
            id: 0,
            driver,
            action: Action {
                tab: None,
                verb: Verb::Open { url },
            },
        }) {
            self.note = why;
        }
    }

    pub(super) fn finish_action(&mut self, result: Result<String, String>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if let Err(reason) = &result {
            self.note = reason.clone();
            self.driver = None;
            self.requested = None;
        } else {
            self.activity = match pending.task.action.verb {
                Verb::Open { .. } => "· opened a tab",
                Verb::Navigate { .. } => "· opened page",
                Verb::Select => "· switched tabs",
                Verb::Read | Verb::Tree => "· read page",
                Verb::Find { .. } => "· searched page",
                Verb::Click { .. } => "· clicked",
                Verb::Fill { .. } | Verb::Type { .. } => "· edited field",
                Verb::Scroll { .. } => "· scrolled",
                Verb::Screenshot => "· took screenshot",
                Verb::Console => "· read console",
                Verb::Network => "· read requests",
                Verb::Computer { .. } => "· used the page",
                Verb::Tabs | Verb::Close => "",
            }
            .into();
        }
        if pending.task.id != 0 {
            self.answers.push(WireCommand::BrowserAnswer {
                id: pending.task.id,
                result,
            });
        }
    }

    pub(super) fn interrupt(&mut self, reason: &str) {
        if self.pending.is_some() {
            if let Some(web) = &self.web {
                web.act("stop", "");
            }
            if let Some(ssh) = &mut self.ssh {
                ssh.cancel();
            }
            self.finish_action(Err(reason.into()));
        }
    }

    pub(crate) fn reset_actions(&mut self) {
        self.interrupt("Browser connection changed");
        self.answers.clear();
    }

    pub(crate) fn replies(&mut self) -> Vec<WireCommand> {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| Instant::now() >= p.deadline)
        {
            self.interrupt("The browser request timed out");
        }
        std::mem::take(&mut self.answers)
    }

    pub(super) fn asking(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.stage == Stage::Ask)
    }

    fn allow(&mut self, scope: Option<Scope>) {
        let Some(p) = &self.pending else { return };
        if let Some(choice) = scope
            && self.save_grant(&p.origin, choice).is_err()
        {
            self.interrupt("Could not save site permission");
            return;
        }
        let p = self.pending.as_mut().unwrap();
        p.once = scope.is_none();
        p.stage = Stage::Ready;
    }

    pub(super) fn approval(&mut self, ui: &mut Ui, area: Rect) {
        let Some(p) = self.pending.as_ref() else {
            return;
        };
        let project = self.grant(&p.origin).project_available();
        let card = area.shrink2(vec2(18., 18.));
        let mut ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("approve", p.task.id))
                .max_rect(card),
        );
        ui.set_clip_rect(card.intersect(ui.clip_rect()));
        ui.add_space((card.height() * 0.22).max(0.));
        ui.heading(format!("Allow {} to use this site?", p.task.driver));
        ui.add_space(4.);
        ui.label(egui::RichText::new(&p.origin).strong().color(accent(&ui)));
        ui.label(format!(
            "{} · The agent can read and interact with this page. Only you should sign in.",
            p.task.action.verb.description()
        ));
        let scope = if project {
            "“Allow once” lasts until the page changes. Project access saves this site and port for this workspace until reset. “Always allow” covers this site across workspaces on this machine."
        } else {
            "“Allow once” lasts until the page changes. “Always allow” lets agents use this site on this machine until you reset access."
        };
        ui.label(egui::RichText::new(scope).color(dim(&ui)));
        ui.add_space(8.);
        let height = if project { 68. } else { 36. };
        let enabled = ui.min_rect().bottom() + height < card.bottom();
        let always = |ui: &mut Ui, browser: &mut Browser| {
            if ui
                .button("Always allow")
                .on_hover_text("Reset approvals from Browser options")
                .clicked()
            {
                browser.allow(Some(Scope::Profile));
            }
        };
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Don’t allow").clicked() {
                    self.interrupt("The person declined site access. Do not retry");
                }
                if ui
                    .button("Allow once")
                    .on_hover_text("Until this document changes")
                    .clicked()
                {
                    self.allow(None);
                }
                if !project {
                    always(ui, self);
                }
            });
            if project {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Allow for this project")
                        .on_hover_text("This site and port only, in this workspace")
                        .clicked()
                    {
                        self.allow(Some(Scope::Project));
                    }
                    always(ui, self);
                });
            }
        });
    }

    pub(super) fn drive(&mut self, web: &mac::Web, state: &State, actual: &str) {
        // show() temporarily owns the Web, so interrupt() alone cannot
        // invalidate an in-flight command while checking this frame.
        let running = self
            .pending
            .as_ref()
            .is_some_and(|p| p.stage == Stage::Script);
        self.advance(state, |task| web.command(task, actual));
        if running && self.pending.is_none() {
            web.act("cancel-action", "");
        }
    }

    fn advance(&mut self, state: &State, submit: impl FnOnce(&Task)) {
        if self.generation != state.generation {
            self.once = None;
            self.generation = state.generation;
        }
        let Some(p) = self.pending.as_ref() else {
            return;
        };
        if p.tab != self.id || Instant::now() >= p.deadline || self.taken {
            self.interrupt("Browser request cancelled");
            return;
        }
        if p.stage == Stage::Ask {
            return;
        }
        if p.stage == Stage::Ready && p.task.action.verb.destination().is_some() {
            if self.failed && self.requested.is_none() {
                self.finish_action(Err(self.note.clone()));
            } else if self.requested.is_none() {
                self.pending.as_mut().unwrap().stage = Stage::Loading;
            }
            return;
        }
        if self.failed {
            self.finish_action(Err(self.note.clone()));
            return;
        }
        if p.stage == Stage::Loading {
            // Moving within a document to a fragment need not start a
            // provisional navigation. Chromium still reports the final URL.
            let fragment = p
                .task
                .action
                .verb
                .destination()
                .is_some_and(|url| url.contains('#') && url == state.url);
            if state.waiting() || (state.generation == p.generation && !fragment) {
                return;
            }
            if site(&state.url).as_ref() != Ok(&p.origin) {
                self.finish_action(Err(
                    "Navigation ended on another site. Request access there before continuing."
                        .into(),
                ));
                return;
            }
            if p.once {
                self.once = Some(p.origin.clone());
            }
            self.finish_action(Ok(format!("Tab {}", self.id)));
            return;
        }
        if p.generation != state.generation || site(&state.url).as_ref() != Ok(&p.origin) {
            self.finish_action(Err("The page changed. Request permission again".into()));
            return;
        }
        if p.stage == Stage::Script {
            let Some(answer) = state.answer.as_ref().filter(|a| a.id == p.task.id) else {
                return;
            };
            let result = if !answer.error.is_empty() {
                Err(answer.error.clone())
            } else {
                Ok(answer.output.clone())
            };
            self.finish_action(result);
            return;
        }
        if state.waiting() {
            return;
        }
        let task = p.task.clone();
        if p.once {
            self.once = Some(p.origin.clone());
        }
        match task.action.verb {
            Verb::Select => self.finish_action(Ok(format!("Tab {}", self.id))),
            Verb::Close => {
                self.finish_action(Ok(format!("Closed tab {}", self.id)));
                self.closing = true;
            }
            _ => {
                submit(&task);
                self.pending.as_mut().unwrap().stage = Stage::Script;
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn check_approvals() {
    use egui::{Context, Event, Pos2, RawInput, Shape};
    let ctx = Context::default();
    crate::style::install(&ctx);
    let click = |b: &mut Browser, button: &str| {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(425., 410.));
        let paint = |b: &mut Browser, events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(area),
                    events,
                    ..Default::default()
                },
                |ui| {
                    b.approval(ui, area);
                },
            );
            output.textures_delta.clear();
            output.shapes
        };
        paint(b, vec![]);
        let pos = paint(b, vec![])
            .into_iter()
            .find_map(|s| match s.shape {
                Shape::Text(t) if t.galley.text() == button => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{button} was missing"));
        paint(b, vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            paint(
                b,
                vec![Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    };
    let task = |id, url: &str| Task {
        id,
        driver: "Codex".into(),
        action: Action {
            tab: None,
            verb: Verb::Open { url: url.into() },
        },
    };
    let url = "http://localhost:5173/harvest?token=hidden";
    let profile = || Browser {
        profile: "approval-test".into(),
        ..Default::default()
    };
    let mut b = profile();
    assert!(matches!(
        b.start(task(1, "https://login.example.com")),
        Some(WireCommand::BrowserAnswer { result: Err(_), .. })
    ));
    assert!(!b.open);
    assert!(b.start(task(2, url)).is_none());
    assert!(b.asking());
    click(&mut b, "Don’t allow");
    assert!(b.requested.is_none());
    assert!(
        matches!(&b.replies()[..],[WireCommand::BrowserAnswer{id:2,result:Err(why)}] if why.contains("declined"))
    );
    assert!(b.start(task(3, url)).is_none());
    click(&mut b, "Allow once");
    assert!(!b.asking() && b.pending.as_ref().unwrap().once);
    b.toggle();
    assert!(matches!(
        &b.replies()[..],
        [WireCommand::BrowserAnswer {
            id: 3,
            result: Err(_)
        }]
    ));
    assert!(b.start(task(4, url)).is_none());
    assert!(b.asking());
    b.interrupt("cancel");
    b.bind_project("/first");
    assert!(b.start(task(8, url)).is_none());
    click(&mut b, "Allow for this project");
    assert!(!b.asking());
    let mut again = profile();
    again.bind_project("/first");
    assert!(again.start(task(9, url)).is_none());
    assert!(!again.asking());
    again.bind_project("/second");
    assert!(again.start(task(10, url)).is_none());
    assert!(again.asking());
    b.bind_project("/second");
    assert!(b.start(task(11, url)).is_none());
    assert!(b.asking());
    click(&mut b, "Always allow");
    assert!(!b.asking());
    let mut next = profile();
    assert!(next.start(task(5, url)).is_none());
    assert!(!next.asking());
    next.interrupt("cancel");
    assert!(next.start(task(6, "http://localhost:5174/")).is_none());
    assert!(next.asking());
    let mut remote = Browser {
        profile: "another-machine".into(),
        ..Default::default()
    };
    remote.request(url.into(), Some("Codex".into()));
    assert!(remote.asking());
    next.forget_grants();
    let mut later = profile();
    later.request(url.into(), Some("Codex".into()));
    assert!(later.asking());
    later.take(&mut vec![]);
    assert!(later.requested.is_none());
    assert!(
        matches!(later.start(task(7,url)),Some(WireCommand::BrowserAnswer{result:Err(why),..}) if why.contains("took over"))
    );
}

#[cfg(test)]
pub(crate) fn check_document_reply() {
    let mut b = Browser::default();
    b.new_tab();
    b.url = "http://localhost:3000/home".into();
    b.generation = 3;
    b.once = Some(site(&b.url).unwrap());
    // Each answer belongs to both the request and its approved document.
    for (id, verb) in [(7, Verb::Console), (8, Verb::Network)] {
        let task = Task {
            id,
            driver: "Codex".into(),
            action: Action {
                tab: Some(b.id),
                verb,
            },
        };
        assert!(b.start(task).is_none());
        let mut state = State {
            generation: 3,
            url: b.url.clone(),
            ..State::default()
        };
        let mut dispatched = None;
        b.advance(&state, |t| dispatched = Some(t.id));
        assert_eq!(dispatched, Some(id));
        state.answer = Some(Answer::new(id - 1, Ok("stale".into())));
        b.advance(&state, |_| panic!("duplicate command"));
        assert!(b.replies().is_empty());
        state.answer = Some(Answer::new(id, Ok("orchard".into())));
        if id == 8 {
            state.generation += 1;
        }
        b.advance(&state, |_| panic!("duplicate command"));
        let replies = b.replies();
        let [
            WireCommand::BrowserAnswer {
                id: response,
                result,
            },
        ] = replies.as_slice()
        else {
            panic!("missing reply")
        };
        assert_eq!(*response, id);
        if id == 7 {
            assert_eq!(result.as_deref().unwrap(), "orchard");
        } else {
            assert!(result.as_ref().unwrap_err().contains("page changed"));
            assert!(b.once.is_none());
        }
    }
}
