//! Work on another of the person's machines, on screen (`crate::handoff` does the crossing).
//! Approve on… beside Approve sends the waiting plan to a machine to be carried out there; a tab's
//! Move to Machine takes an agent there with its conversation, and Move to This Machine brings one back.
//! An agent elsewhere has a tab here all the same, which shows it over SSH and is named with
//! its machine; Review Changes from the machine reads what it changed there, as a commit.
//!
//! What crosses the network happens away from the screen. Each crossing gives back what to do
//! here once it's over, which the loop runs as it comes (`poll_handoffs`).

use super::*;
use crate::handoff::{self, Answer, Link, Machine};
use crate::hold::Away;

/// What to do here once a crossing is over.
pub(super) type Done = Box<dyn FnOnce(&mut App) + Send>;

/// What's said while the waiting plan is on its way, should it be pressed again meanwhile.
const STILL_SENDING: &str = "Still reaching the other machine: wait a moment";

impl App {
    /// The machines work can go to: the person's, as Cellix Desktop and their SSH
    /// configuration name them.
    pub(crate) fn machines(&self) -> Vec<Machine> {
        if let Some(known) = &self.known_machines {
            return known.clone();
        }
        let Some(home) = crate::settings::home() else {
            return Vec::new();
        };
        let var = |name: &str| std::env::var(name).ok();
        handoff::machines(&home, &var)
    }

    /// Lets tests name the machines work can go to.
    #[cfg(test)]
    pub(crate) fn pretend_machines(&mut self, machines: Vec<Machine>) {
        self.known_machines = Some(machines);
    }

    fn link_to(&self, machine: &str) -> Option<Link> {
        handoff::find_machine(machine, &self.machines())
            .ok()
            .map(Link::new)
    }

    /// Does `work` away from the screen, and what it gives back here once it's done.
    fn hand_off(&mut self, work: impl FnOnce() -> Done + Send + 'static) {
        let (done, result) = crate::wake::channel();
        std::thread::spawn(move || {
            let _ = done.send(work());
        });
        self.handoffs.push(result);
    }

    /// Runs what each crossing that's over left to do here. Says whether any was.
    pub(super) fn poll_handoffs(&mut self) -> bool {
        let mut finished = Vec::new();
        self.handoffs.retain(|result| match result.try_recv() {
            Ok(done) => {
                finished.push(done);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        });
        let any = !finished.is_empty();
        for done in finished {
            done(self);
        }
        any
    }

    /// Whether a crossing is under way, so a plan it carries isn't answered twice: says so.
    pub(super) fn handing_off(&mut self) -> bool {
        if self.handoffs.is_empty() {
            return false;
        }
        self.say(STILL_SENDING);
        true
    }

    /// The menu Approve on… drops: each machine of the person's, by its name, and how SSH reaches
    /// it where that isn't its name. With none, a row that says where they come from.
    pub(super) fn show_run_on_menu(&mut self, (x, top): (u16, u16)) {
        let items = self.machine_items(MenuAction::RunOn);
        // Over the bar, its foot clear of the bar's edge as a menu over the foot's bar is, so
        // the buttons it came from stay in view: dropped under its button it stood over
        // Approve, and a whole row over the bar it floated away from it.
        let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
        let height = Menu::new((x, 0), items.clone(), &*self.view.measure, screen)
            .area()
            .h;
        let y = top.saturating_sub(height).max(1);
        let mut menu = Menu::new((x, y), items, &*self.view.measure, screen);
        menu.over(f32::from(x), &*self.view.measure, screen);
        self.view.overlay = Overlay::Menu(menu);
    }

    /// A row for each machine, doing `action` with its name.
    fn machine_items(&self, action: impl Fn(String) -> MenuAction) -> Vec<MenuItem> {
        let machines = self.machines();
        if machines.is_empty() {
            return vec![
                MenuItem::new(
                    "No machines yet: add one to ~/.ssh/config or Cellix Desktop",
                    MenuAction::Submenu,
                )
                .when(false),
            ];
        }
        machines
            .into_iter()
            .map(|machine| {
                let item = MenuItem::new(machine.name.clone(), action(machine.name.clone()));
                if machine.destination == machine.name {
                    item
                } else {
                    item.detail(machine.destination)
                }
            })
            .collect()
    }

    /// The agent whose plan waits, by its program, where it's one that can work elsewhere;
    /// Claude Code otherwise.
    fn plan_program(&self) -> &'static str {
        let author = self.agents.plan_author().and_then(handoff::agent_named);
        author.map_or("claude", |(program, _)| program)
    }

    /// Approve on… and a machine: the waiting plan, as approving it would leave it, goes to that
    /// machine, where its agent starts in the project's folder to carry it out, and a tab here
    /// shows it. Only once it has started there is the plan answered, as approved, and the agent
    /// here told not to do it: where the folder or branch isn't there, it still waits, and the
    /// bar says why.
    pub(super) fn run_plan_on(&mut self, machine: &str) {
        if self.handing_off() {
            return;
        }
        let Some(path) = self.plan.as_ref().map(|plan| plan.path.clone()) else {
            self.say("No plan is waiting for review");
            return;
        };
        let Some(link) = self.link_to(machine) else {
            self.say(format!("{machine} isn't a machine Cellix knows"));
            return;
        };
        let plan = self.plan_sent();
        let text = (plan.edited.clone())
            .or_else(|| std::fs::read_to_string(&path).ok())
            .unwrap_or_default();
        self.send_plan_to(link, plan, text, None);
    }

    /// The link comes from the machine offered by the server, never from
    /// words sent by the client. Keep the bytes checked at approval, too.
    pub(crate) fn state_run_plan_on(
        &mut self,
        seen: &cellix_wire::state::Plan,
        machine: Machine,
        opened: std::sync::mpsc::Sender<cellix_wire::state::ObjectId>,
    ) -> Result<(), String> {
        let disk = self.state_checked_plan(seen)?;
        if self.machines().iter().find(|m| m.name == machine.name) != Some(&machine) {
            return Err("The machine changed. Choose it again".into());
        }
        let plan = self.plan_sent_with(Some(&disk));
        let text = plan.edited.clone().unwrap_or(disk);
        self.send_plan_to(Link::new(machine), plan, text, Some(opened));
        Ok(())
    }

    fn send_plan_to(
        &mut self,
        link: Link,
        plan: PlanSent,
        text: String,
        opened: Option<std::sync::mpsc::Sender<cellix_wire::state::ObjectId>>,
    ) {
        let program = self.plan_program();
        let root = self.workspace.root().to_path_buf();
        let home = crate::settings::home();
        let size = self.session_size().unwrap_or((100, 30));
        let mut header = handoff::header(&root, home.as_deref(), program, size);
        header.plan = Some(text);
        let name = header.name.clone();
        let there = link.machine.name.clone();
        self.say(format!("Sending the plan to {there}…"));
        self.hand_off(move || {
            let sent = link.send(&header, &[]);
            Box::new(move |app: &mut App| match sent {
                Ok(answer) => {
                    let current = app.plan.as_ref().map(|p| p.request) == plan.request;
                    let said = app.plan_went_elsewhere(plan, &there, &name, &answer.notes);
                    let away = handoff::away_of(&link, program, &answer);
                    if let Some(opened) = opened {
                        if let Some(index) = app.start_away_tab(&name, away, false)
                            && current
                        {
                            let _ = opened.send(app.dock.sessions[index].object);
                        }
                    } else {
                        app.open_away_tab(&name, away);
                    }
                    app.say(said);
                }
                Err(why) => app.say(format!("{why} The plan still waits here.")),
            })
        });
    }

    /// A tab showing the agent `away` says runs on another machine, over SSH, named `name` as
    /// that agent's tab is. Gives its place.
    pub(super) fn open_away_tab(&mut self, name: &str, away: Away) -> Option<usize> {
        self.start_away_tab(name, away, true)
    }

    fn start_away_tab(&mut self, name: &str, away: Away, frame: bool) -> Option<usize> {
        let link = Link::new(Machine {
            name: away.machine.clone(),
            destination: away.destination.clone(),
        });
        let argv = link.attach_argv(&away.socket);
        let mut member = self.member_for(name, &argv)?;
        member.kind = away.program.clone();
        member.away = Some(away);
        let root = self.workspace.root().to_path_buf();
        if frame {
            self.dock.open = true;
        }
        match self.spawn_session(name, &argv, &[], &root, Some(member)) {
            Ok(index) => {
                if frame {
                    self.show_started_session(name, index);
                }
                Some(index)
            }
            Err(e) => {
                self.say(format!("Could not show {name}: {e}"));
                None
            }
        }
    }

    /// `cellix plan send`'s word that it started an agent elsewhere: shown in a tab here.
    pub(super) fn show_remote_request(&mut self, json: &str) -> String {
        #[derive(serde::Deserialize)]
        struct Started {
            name: String,
            away: Away,
        }
        let Ok(started) = serde_json::from_str::<Started>(json) else {
            return "error: that isn't an agent to show".to_string();
        };
        let known = handoff::agent_named(&started.name);
        let reachable = handoff::find_machine(&started.away.destination, &[]).is_ok();
        let Some((program, name)) = known.filter(|_| reachable) else {
            return "error: that isn't an agent to show".to_string();
        };
        let mut away = started.away;
        away.program = program.to_string();
        match self.open_away_tab(name, away) {
            Some(_) => "ok".to_string(),
            None => "error: Cellix couldn't open its tab".to_string(),
        }
    }

    /// Where the tab at `index` shows an agent running elsewhere, that's where.
    pub(super) fn away_at(&self, index: usize) -> Option<Away> {
        let session = self.dock.sessions.get(index)?;
        let member = session.member.as_ref().or_else(|| {
            let stopped = session.stopped.as_ref()?;
            stopped.job.member.as_ref()
        })?;
        member.away.clone()
    }

    /// The tab menu's rows for work on other machines: for an agent here, Move to Machine and
    /// the machines; for one elsewhere, Review Changes from it and Move to This Machine.
    pub(super) fn machine_rows(&self, index: usize) -> Vec<MenuItem> {
        let Some(session) = self.dock.sessions.get(index) else {
            return Vec::new();
        };
        let tab = SessionOf(session.local_id);
        if let Some(away) = self.away_at(index) {
            let review = format!("Review Changes from {}", away.machine);
            return vec![
                MenuItem::new(review, MenuAction::ReviewAway(tab)).when(!session.exited),
                MenuItem::new("Move to This Machine", MenuAction::MoveHere(tab))
                    .when(!session.exited),
            ];
        }
        let movable = handoff::agent_named(&session.name).is_some()
            && session.can_outlive()
            && session.stopped.is_none();
        if !movable {
            return Vec::new();
        }
        let machines = self.machine_items(|machine| MenuAction::MoveTo(tab, machine));
        // Only an agent whose conversation is known can take it along.
        let known = self.agent_word(index).is_some();
        vec![MenuItem::submenu("Move to Machine", machines).when(known)]
    }

    /// Move to Machine: the agent in tab `index` stops here and starts again on `machine` on
    /// the same conversation, its transcript taken there first, and a tab here shows it. That
    /// machine is asked first whether it has the folder, the branch and the agent, and nothing
    /// stops until it says so. Should the move fail after, the agent is kept here to resume.
    pub(super) fn move_to_machine(&mut self, index: usize, machine: &str) {
        // Moving stops it here, which only the person may, closing its tab, for what an earlier
        // Cellix left running (`Session::runs_on`).
        if let Some(session) = self.dock.sessions.get(index)
            && session.runs_on()
        {
            self.say(format!(
                "{} was left running by an earlier Cellix, so only closing its tab stops it, \
                 and it can't move",
                session.name
            ));
            return;
        }
        let Some(link) = self.link_to(machine) else {
            self.say(format!("{machine} isn't a machine Cellix knows"));
            return;
        };
        let Some(session) = self.dock.sessions.get(index) else {
            return;
        };
        let name = session.name.clone();
        let Some((program, _)) = handoff::agent_named(&name) else {
            self.say(format!(
                "{name} can't move to another machine: Cellix moves Claude Code, Codex and Gemini \
                 CLI"
            ));
            return;
        };
        let Some(socket) = session.socket().map(Path::to_path_buf) else {
            self.say(format!(
                "{name} isn't running under a host here, so it can't move"
            ));
            return;
        };
        let key = session.tab_key();
        let Some((agent, id, transcript)) = self.agent_word(index) else {
            self.say(format!(
                "Cellix doesn't know which conversation {name} holds yet, so it can't move it \
                 with it. Try once it has answered something."
            ));
            return;
        };
        if self.resume_args_for(&name, &id).is_none() {
            self.say(format!(
                "{name} can't be told which conversation to pick up, so it can't move with it"
            ));
            return;
        }
        let home = crate::settings::home().unwrap_or_default();
        let transcript = Some(PathBuf::from(&transcript))
            .filter(|path| path.is_file())
            .or_else(|| crate::transcript::find(&agent, &id));
        let base = handoff::agent_home(program, &home);
        let root = self.workspace.root().to_path_buf();
        let carried = (transcript.as_deref())
            .zip(base.as_deref())
            .and_then(|(file, base)| handoff::carry(program, file, &root, base));
        let (Some(transcript), Some(base), Some(_)) = (transcript, base, carried) else {
            self.say(format!(
                "{name}'s conversation isn't where {name} keeps them here, so Cellix can't take \
                 it to {}",
                link.machine.name
            ));
            return;
        };
        let size = self.session_size().unwrap_or((100, 30));
        let mut header = handoff::header(&root, Some(&home), program, size);
        header.resume = Some(id);
        let there = link.machine.name.clone();
        let folder = crate::hold::folder_of(&root);
        self.say(format!("Moving {name} to {there}…"));
        self.hand_off(move || {
            let check = handoff::Header {
                check_only: true,
                ..header.clone()
            };
            if let Err(why) = link.send(&check, &[]) {
                return Box::new(move |app: &mut App| {
                    app.say(format!("{why} {name} goes on here."));
                });
            }
            // It stops first, so the transcript that goes has all it said, and it's kept here
            // to resume should what follows fail. Only once it's seen to end: else it runs on
            // here, as it was, and nothing goes.
            // Whether it goes on here, or may, is said: one that may still run after it was
            // told to end doesn't (Codex's 68ef337a review, 5).
            let claim = match stop_kept(&socket, &folder, &there) {
                Ok(claim) => claim,
                Err(why) => {
                    return Box::new(move |app: &mut App| {
                        app.say(format!("{name} didn't move: {why}."));
                    });
                }
            };
            let carried = handoff::carry(program, &transcript, &root, &base).unwrap_or_default();
            header.files = carried.iter().map(|(c, _)| c.clone()).collect();
            let files: Vec<PathBuf> = carried.into_iter().map(|(_, file)| file).collect();
            let sent = send_moving(&socket, &link, &header, &files);
            // Its claim is let go only once what came of it is taken in here.
            Box::new(move |app: &mut App| {
                app.moved_away(&key, &name, program, &link, sent);
                drop(claim);
            })
        });
    }

    /// The end of a move to another machine: the tab here shows the agent there, and nothing
    /// is kept here to resume; or, where it failed, the tab offers to resume it here.
    pub(super) fn moved_away(
        &mut self,
        key: &str,
        name: &str,
        program: &'static str,
        link: &Link,
        sent: Result<Answer, handoff::Unsent>,
    ) {
        let folder = crate::hold::folder_of(self.workspace.root());
        let record = crate::hold::stopped(&folder)
            .into_iter()
            .find(|r| r.key().as_deref() == Some(key));
        let index = self.dock.sessions.iter().position(|s| s.tab_key() == key);
        let there = &link.machine.name;
        match sent {
            Ok(answer) => {
                if let Some(record) = &record {
                    record.forget();
                }
                if let Some(index) = index {
                    self.dock.close(index);
                }
                self.open_away_tab(name, handoff::away_of(link, program, &answer));
                self.say(format!("{name} moved to {there}, with its conversation"));
            }
            Err(why) => {
                // Its answer never came: it may have started there, so its record here says
                // so, and isn't offered as though nothing had (9502151b review, 5).
                let lost = matches!(why, handoff::Unsent::Lost(_));
                let mut record = record;
                if lost && let Some(record) = &mut record {
                    record.may_run_on(there);
                }
                if let (Some(index), Some(record)) = (index, record) {
                    let size = self.session_size().unwrap_or((80, 24));
                    self.dock.sessions[index] = Session::stopped(record, size, self.cell_size());
                }
                if lost {
                    self.say(format!(
                        "{why} {name} stopped here, and may have started on {there}: look there \
                         before resuming it here."
                    ));
                } else {
                    self.say(format!(
                        "{why} {name} stopped here, and Resume picks its conversation up again."
                    ));
                }
            }
        }
    }

    /// Move to This Machine: the agent tab `index` shows stops on its machine, its conversation comes
    /// here, and it starts again here on it, in this tab's place.
    pub(super) fn move_here(&mut self, index: usize) {
        let Some(away) = self.away_at(index) else {
            return;
        };
        let session = &self.dock.sessions[index];
        let name = session.name.clone();
        let key = session.tab_key();
        if crate::ask::find(&away.program, &self.side_path()).is_none() {
            self.say(format!(
                "{name} isn't installed here, so it can't move here. Install it, then try again"
            ));
            return;
        }
        let link = Link::new(Machine {
            name: away.machine.clone(),
            destination: away.destination.clone(),
        });
        let root = self.workspace.root().to_path_buf();
        let size = self.session_size().unwrap_or((100, 30));
        self.say(format!("Bringing {name} here from {}…", away.machine));
        self.hand_off(move || {
            let answer = link.take(&away, &root, size);
            Box::new(move |app: &mut App| app.moved_here(&key, &name, &away, answer))
        });
    }

    /// The end of Move to This Machine: the agent starts here on the conversation that came, in the tab
    /// that showed it there.
    fn moved_here(&mut self, key: &str, name: &str, away: &Away, answer: Answer) {
        if !answer.ok {
            self.say(answer.error);
            return;
        }
        let index = self.dock.sessions.iter().position(|s| s.tab_key() == key);
        let program = away.program.as_str();
        let (env, mut launch) = self.agent_launch(program);
        if let Some(args) = self.resume_args_for(name, &answer.resume) {
            let at = 1 + crate::agents::launch_args(program).len();
            launch.splice(at..at, args);
        }
        let previous = self.current_splits();
        let place = index.map(|i| layouts::key(&self.dock.sessions[i]));
        if let Some(index) = index {
            self.dock.sessions[index].stop();
            self.dock.close(index);
        }
        let count = self.dock.sessions.len();
        let root = self.workspace.root().to_path_buf();
        self.start_session(name, &launch, &env, &root);
        if let (Some(at), Some(place)) = (index, place)
            && self.dock.sessions.len() > count
        {
            let started = self.dock.sessions.remove(count);
            let at = at.min(count);
            self.dock.sessions.insert(at, started);
            self.dock.active = Some(at);
            self.dock.splits = previous;
            self.dock
                .splits
                .replace(&place, layouts::key(&self.dock.sessions[at]));
            self.fit_dock();
        }
        self.say(format!(
            "{name} is here now, with its conversation. What it changed is still in {}'s copy of \
             the project",
            away.machine
        ));
    }

    /// Review Changes from a machine: what the agent the tab shows changed there since it began,
    /// brought here as a commit and opened in Review, to read as any agent's.
    pub(super) fn review_away(&mut self, index: usize) {
        let Some(away) = self.away_at(index) else {
            return;
        };
        let root = self.workspace.root().to_path_buf();
        if away.base.is_empty() {
            self.say(format!(
                "{} wasn't in git when the agent began, so there's nothing to compare with",
                away.machine
            ));
            return;
        }
        let link = Link::new(Machine {
            name: away.machine.clone(),
            destination: away.destination.clone(),
        });
        let there = away.machine.clone();
        // What it opens is the asking window's, whichever is in hand when it has come.
        let (view, behalf) = (self.views.current, self.view.behalf);
        self.say(format!("Reading what changed on {there}…"));
        self.hand_off(move || {
            let read = link.changes(&away, &root);
            Box::new(move |app: &mut App| match read {
                Ok(commit) => {
                    app.with_view(view, |app| {
                        let old = std::mem::replace(&mut app.view.behalf, behalf);
                        app.show_fixed(crate::review::Fixed::Commit(commit), None);
                        app.view.behalf = old;
                    });
                    app.say(format!(
                        "Showing what changed on {there} since the agent began, read only"
                    ));
                }
                Err(why) => app.say(why),
            })
        });
    }
}

/// Sends the move of the agent `stop_kept` kept aside at `socket`, its record marked first as
/// moving to `link`'s machine, so that until the answer comes nothing resumes it here as
/// though nothing had started there, even a Cellix started again meanwhile. Only a refusal
/// takes the mark away; one that can't be made sends nothing (Codex's 68ef337a review, 3).
pub(super) fn send_moving(
    socket: &Path,
    link: &Link,
    header: &handoff::Header,
    files: &[PathBuf],
) -> Result<Answer, handoff::Unsent> {
    if let Err(e) = crate::hold::mark_moving(socket, &link.machine.name) {
        return Err(handoff::Unsent::Refused(format!(
            "Cellix couldn't note here where it was going ({e}), so nothing went."
        )));
    }
    let sent = link.send(header, files);
    if matches!(sent, Err(handoff::Unsent::Refused(_))) {
        crate::hold::unmark_moving(socket);
    }
    sent
}

/// What's said of an agent whose host may still run after it was told to end.
#[cfg(unix)]
const UNSURE: &str =
    "Its conversation is kept: once you've looked for it, its card can resume it here anyway";

/// Stops the program a host holds, keeping its record to resume as Stop and Quit does, and
/// waits for the host to say its program ended, on the connection it was told on: one that only
/// let that connection go, as a host does a viewer it drops, may still run (9502151b review,
/// 3). The host is
/// reached first, as the one the notes beside it name, in the workspace's own `folder`, and
/// only then is anything kept aside: the notes are what prove it's the one, and kept aside
/// first, it couldn't be reached, so it was never stopped and ran on while the move started it
/// again elsewhere (972979ce review, 4). Says why if it couldn't be stopped, and then it runs
/// on, with everything put back as it was. A host told to end that didn't say it had may still
/// run, or end a moment later: what was kept aside stays there, offered only once that host is
/// gone (`hold::keep_unsure`). One move of it at a time: the claim it gives is held until it's
/// sent (Codex's 68ef337a review, 4 and 5).
pub(super) fn stop_kept(
    socket: &Path,
    folder: &Path,
    there: &str,
) -> Result<crate::hold::Moving, String> {
    #[cfg(unix)]
    {
        // Said with this machine's name, as the far side's words name its own (#137, B).
        let machine = crate::app::machine_name();
        let claim = crate::hold::claim_move(socket).ok_or_else(|| {
            format!("it's already moving, so it wasn't moved again, and stays on {machine}")
        })?;
        let held = crate::hold::Held::connect_in(socket, folder).map_err(|e| {
            format!("Cellix couldn't reach its host ({e}), so it stays on {machine}")
        })?;
        let (gone, over) = std::sync::mpsc::channel();
        // What it says as it goes is taken, and kept until it has gone.
        let (said, _taken) = std::sync::mpsc::channel::<Vec<u8>>();
        held.listen(said, move || {
            let _ = gone.send(());
        })
        .map_err(|e| format!("Cellix couldn't hear its host ({e}), so it stays on {machine}"))?;
        // Marked as moving, and as may still run here, before it's kept aside (Codex's
        // 0efc280e review, 5).
        if let Err(why) = crate::hold::keep_to_move(socket, there) {
            return Err(format!(
                "Cellix {why}, which keeps what resumes it, so it wasn't stopped, and stays \
                 on {machine}"
            ));
        }
        held.kill();
        if over
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_err()
        {
            // Nothing went there, so it isn't moving; it may still run here.
            crate::hold::keep_unsure(socket);
            crate::hold::unmark_moving(socket);
            return Err(format!(
                "its host didn't end when told to, so it may still run on {machine}. {UNSURE}"
            ));
        }
        if !held.program_ended() {
            crate::hold::keep_unsure(socket);
            crate::hold::unmark_moving(socket);
            return Err(format!(
                "its host let Cellix go without saying it ended, so it may still run on \
                 {machine}. {UNSURE}"
            ));
        }
        held.settle_seen();
        Ok(claim)
    }
    #[cfg(not(unix))]
    {
        let _ = (socket, folder, there);
        Err("only a host on Unix can be stopped to move".into())
    }
}
