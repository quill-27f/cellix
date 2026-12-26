//! Agents starting, messaging and waiting for each other, as `cellix agent` asks, apart from
//! any screen: the calls under way, what each agent last said through its hooks, and what its
//! parent has heard of it. It works on the sessions it's given, whoever holds them: the app's
//! own tabs, or a broker's views of the same programs. What only a person can see or answer
//! (a line in the status bar, the card that asks whether an agent may start, a new tab) it
//! leaves as `Effect`s for whoever holds it.
//!
//! A call is answered at once or kept until it can be: a start waits for the person's yes and
//! for the agent to be ready, a message for the person to stop typing into that agent, and a
//! wait for the agent to stop working. Each is looked at again on every poll, and each has a
//! deadline, so a caller always hears back.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use cellix_agent::team::{self, Answer, Asked, Call, Caller, Children, code};
use cellix_agent::{AgentEvent, AgentState};
use serde_json::{Value, json};

use crate::dock::{Gone, Session};
use crate::hold::Member;

/// How long after a person's last key in an agent a message to it waits.
const QUIET: Duration = Duration::from_secs(3);
/// How long a prompt the person has begun holds a message back, from their last key.
const DRAFT: Duration = Duration::from_secs(60);
/// Between a message's paste and its Enter, so the program sees them apart.
const ENTER_GAP: Duration = Duration::from_millis(200);
/// How long a program that says nothing of itself must have been quiet to be ready.
const SETTLED: Duration = Duration::from_millis(800);
/// How long a program has, once a message is entered, to say it took it before what it said
/// last counts again.
pub(crate) const TAKING: Duration = Duration::from_secs(5);
/// How long a start's call waits for the person to say yes. The ask itself stays until they
/// answer it, and the agent that asked is told what they chose: one gone at 90 seconds left
/// the agent's work blocked, with nothing to show the person it had asked (the person, 13
/// December 2026).
pub(crate) const CONSENT_WAIT: Duration = Duration::from_secs(90);
/// Lines of a screen `read` gives when not told how many.
const SCREEN_LINES: usize = 60;

/// What the team leaves for whoever holds it to do, as only they can.
#[derive(Debug)]
pub(crate) enum Effect {
    /// A line for the status bar.
    Say(String),
    /// A start waits for the person's yes: it waits with what else waits for them, under
    /// `key`, on behalf of the tab named `session`.
    Asking {
        key: String,
        title: String,
        detail: String,
        session: String,
        /// The agent that asks, by the name others reach it by, and what it would start.
        caller: Option<String>,
        start: Start,
    },
    /// What waited under this key no longer does.
    Answered(String),
    /// The person said agents here may always start others: keep it.
    KeepAlways,
    /// Start this, as a session of its own, and say how it went with `Team::launched`.
    Launch(Start),
}

/// What an agent is doing, as its hooks last said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    /// Started, and hasn't said anything yet.
    Starting,
    Working,
    /// Asking the person something: leave to run a command, a question, a plan.
    Asking(String),
    /// Its turn is over, or it hasn't had one.
    Done(String),
    /// Its turn stopped on an error.
    Failed(String),
    Exited,
    /// A program that says nothing of itself, which is working until it ends.
    Running,
}

/// What a helper is doing, as its row in the Agents list says it, and so peek's header: a turn
/// it finished is done, a dot at its row's end, as one with a tab has it until that's in front;
/// one ready for a turn it hasn't had is done too. Its row stood with no mark under a heading
/// that counted it (172).
pub(crate) fn urgency(doing: &Doing) -> crate::agents::Urgency {
    use crate::agents::Urgency;
    match doing {
        Doing::Asking(_) => Urgency::NeedsYou,
        Doing::Done(_) => Urgency::Done,
        doing if doing.working() => Urgency::Working,
        _ => Urgency::Idle,
    }
}

impl Doing {
    pub(crate) fn word(&self) -> &'static str {
        match self {
            Doing::Starting => "starting",
            Doing::Working => "working",
            Doing::Asking(_) => "asking",
            Doing::Done(_) => "done",
            Doing::Failed(_) => "error",
            Doing::Exited => "exited",
            Doing::Running => "running",
        }
    }

    pub(crate) fn working(&self) -> bool {
        matches!(self, Doing::Starting | Doing::Working | Doing::Running)
    }

    pub(crate) fn detail(&self) -> &str {
        match self {
            Doing::Asking(d) | Doing::Done(d) | Doing::Failed(d) => d,
            _ => "",
        }
    }
}

/// An agent to start, as a run asked.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Start {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) program: Vec<String>,
    pub(crate) folder: PathBuf,
    pub(crate) task: Option<String>,
    /// The task goes in as the program's last argument, so it's delivered with the start
    /// itself and nothing is typed or waited for once the program is up.
    pub(crate) task_arg: bool,
    pub(crate) parent: Option<String>,
    pub(crate) outlive: bool,
    /// Who asked, as the card's sentence names them: the agent, as "Claude Code", or "An
    /// agent" or "You".
    pub(crate) by: String,
    /// Which of them, by its tab's name, where that isn't the agent's own: said after the
    /// sentence, quietly (`which`). Tabs are named by their work, and as the sentence's subject
    /// a name such as "Review the queue" read as an order: "Review the queue wants to start
    /// Codex" (0.12.0's last review, 170 and 171).
    pub(crate) tab: Option<String>,
    /// Where it runs, as the card says it: None for this folder. Worked out as the start is
    /// asked for, so drawing the card asks nothing of the disk.
    pub(crate) place: Option<String>,
    /// Variables it's started with besides Cellix's own, as `team::started_with` allows.
    #[serde(default)]
    pub(crate) env: Vec<String>,
    /// The approved harness's role it starts as: a label, never a right (#198).
    #[serde(default)]
    pub(crate) role: Option<String>,
    /// Said with the answer to the run: an agent that started one with no role, where the
    /// harness has roles, is told which and how to say it.
    #[serde(default)]
    pub(crate) note: Option<String>,
}

impl Start {
    /// Which agent asked, after a sentence about it: " · " and its tab's name, or nothing.
    pub(crate) fn which(&self) -> String {
        self.tab
            .as_ref()
            .map_or_else(String::new, |tab| format!(" · {tab}"))
    }

    /// What the card calls what it starts: the agent's name, or the command.
    pub(crate) fn what(&self) -> String {
        match self.kind.as_str() {
            "command" => {
                let mut words = self.program.iter();
                let program = words.next().map(|p| {
                    let name = Path::new(p).file_name().and_then(|n| n.to_str());
                    name.unwrap_or(p).to_string()
                });
                program
                    .into_iter()
                    .chain(words.cloned())
                    .collect::<Vec<_>>()
                    .join(" ")
            }
            kind => crate::agents::display_name(kind).to_string(),
        }
    }

    pub(crate) fn agent(&self) -> bool {
        self.kind != "command"
    }
}

/// A call still under way.
pub(crate) struct Pending {
    /// The caller's own session, by name, when it has one.
    pub(crate) caller: Option<String>,
    reply: Sender<String>,
    pub(crate) until: Instant,
    pub(crate) step: Step,
    /// A note Cellix types into a parent of its own accord, which nobody waits on.
    note: bool,
    /// An ask the person didn't answer while its call waited: the call has been answered, and
    /// what they choose is typed into the agent that asked.
    pub(crate) late: bool,
    /// A card's own number, given as it's queued, which its row's key carries: an Allow
    /// pressed on one card never answers another come under the same key (0.39.2).
    pub(crate) card: u64,
}

/// The key of the card asking to start `name`, numbered `card`.
pub(crate) fn card_key(name: &str, card: u64) -> String {
    format!("start:{name}#{card}")
}

/// The number a card's key carries: none from a Cellix of before 0.39.2, whose keys name the
/// agent alone.
pub(crate) fn card_of_key(key: &str) -> Option<u64> {
    key.strip_prefix("start:")?.rsplit_once('#')?.1.parse().ok()
}

/// The number of a card queued now, unique in this process.
fn next_card() -> u64 {
    static CARDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    CARDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Pending {
    /// The key a consent card is asked and answered under: the agent's name and the card's own
    /// number, minted where the card is queued, so an answer to one card never answers another
    /// asked for the same name (0.39.2).
    pub(crate) fn card_key(&self) -> Option<String> {
        match &self.step {
            Step::Consent(start) => Some(card_key(&start.name, self.card)),
            _ => None,
        }
    }

    /// The agent a message is on its way to.
    fn target(&self) -> Option<&str> {
        match &self.step {
            Step::Message { name, .. } => Some(name),
            _ => None,
        }
    }

    /// Whether this is the caller `parent` waiting on its child `child`, or on its children.
    fn waits_on(&self, parent: &str, child: &str) -> bool {
        self.caller.as_deref() == Some(parent)
            && match &self.step {
                Step::Wait {
                    on: On::One(name), ..
                } => name == child,
                Step::Wait {
                    on: On::Children(_),
                    ..
                } => true,
                _ => false,
            }
    }
}

/// How far a message on its way in has come. From its first wait for another's Enter it's for
/// one session, by its `local_id`: its name can be another's by the time it goes in.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stage {
    New,
    /// Another's text went in there and waits for its Enter, or did as this began to wait, with
    /// so many Enters refused there by then (`Team::cuts`).
    Waits {
        session: usize,
        cuts: u64,
    },
    /// Its text went in, and its Enter is due.
    Typed {
        session: usize,
        at: Instant,
    },
}

pub(crate) enum Step {
    /// Answered: nothing is left to do.
    Answered,
    /// Waiting for the person to say whether this may start.
    Consent(Start),
    /// Said yes to, and waiting for whoever holds the team to start it.
    Launching(Start),
    /// Started, and waiting to be ready for its task.
    Ready {
        name: String,
        kind: String,
        task: Option<String>,
        /// Said with its answer (`Start::note`).
        note: Option<String>,
    },
    /// A message waiting for the person to stop typing, and then for its Enter.
    Message {
        name: String,
        text: String,
        force: bool,
        stage: Stage,
        then: Then,
    },
    /// Waiting for an agent, or the caller's children, to stop working.
    Wait {
        on: On,
        /// How many messages the caller had had when it began, as one more ends it.
        messages: u64,
        /// When the message it waits on went in, after `send --wait`.
        sent: Option<Instant>,
    },
}

/// What a message does once it's in.
pub(crate) enum Then {
    Reply(Value),
    Wait,
}

pub(crate) enum On {
    One(String),
    Children(Children),
}

/// The agents of this workspace as each other's, and the calls between them under way.
pub(crate) struct Team {
    pub(crate) pending: Vec<Pending>,
    /// Starts waiting for the person's yes; the first one's card shows.
    pub(crate) asking: VecDeque<Pending>,
    /// What each named session last said through its hooks, and when it came.
    pub(crate) heard: HashMap<String, (AgentEvent, Instant)>,
    /// How many turns each named session's own word has said were over: working, then not.
    /// Counted as each word comes, so a whole turn heard between two looks is still one, and
    /// what waits on a turn needn't know when it began.
    pub(crate) turns: HashMap<String, u64>,
    /// Those whose last word was that they're on a turn.
    on_turn: HashSet<String>,
    /// Messages Cellix has typed into each named session, which end a wait it's in.
    pub(crate) messages: HashMap<String, u64>,
    /// What closed agents last showed, by name, for a read after their tabs are gone.
    pub(crate) gone: HashMap<String, Gone>,
    /// Whether each member was working at the last look, and how many times it has stopped
    /// since it started, which is news for its parent.
    pub(crate) was_working: HashMap<String, bool>,
    pub(crate) stops: HashMap<String, u64>,
    /// How many of a child's stops its parent has heard of, by (parent, child).
    pub(crate) heard_by: HashMap<(String, String), u64>,
    /// What each member was doing at the last look, by its word, so a change is seen once.
    pub(crate) was: HashMap<String, &'static str>,
    /// What each member did that its parent should hear, counted, with the note that says so:
    /// it needs the person, it stopped on an error, or it ended.
    pub(crate) alerts: HashMap<String, (u64, String)>,
    /// How many of a child's alerts its parent has been told of, or saw, by (parent, child).
    pub(crate) told: HashMap<(String, String), u64>,
    /// Agents here may start others without asking, as the person said.
    pub(crate) always: bool,
    /// How long a message waits after the person's last key, and for a prompt they've begun.
    pub(crate) quiet: Duration,
    pub(crate) draft: Duration,
    /// The name the next agent started is to have, if it's free: the reviewer's.
    pub(crate) wanted: std::cell::RefCell<Option<String>>,
    /// What it has left for whoever holds it to do.
    pub(crate) effects: Vec<Effect>,
    /// The folder's broker runs the team, and this one only keeps what the app shows: what
    /// agents' hooks said, and the cards the broker asks the person through it. It answers no
    /// calls, types nothing in and ends nobody.
    pub(crate) remote: bool,
    /// The sessions, by `local_id`, given a tab of their own once their starter was gone,
    /// so one sent to the background after stays there (#199).
    pub(crate) orphans: HashSet<usize>,
    /// The sessions, by `local_id`, with a message's text typed in and its Enter still to come:
    /// another message waits for that, or the two would go as one.
    entering: HashSet<usize>,
    /// How many times an Enter was refused in each session, by `local_id`, with its message's
    /// text left standing: what waited for that turn isn't typed behind it.
    cuts: HashMap<usize, u64>,
}

impl Default for Team {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            entering: HashSet::new(),
            cuts: HashMap::new(),
            asking: VecDeque::new(),
            heard: HashMap::new(),
            turns: HashMap::new(),
            on_turn: HashSet::new(),
            messages: HashMap::new(),
            gone: HashMap::new(),
            was_working: HashMap::new(),
            stops: HashMap::new(),
            heard_by: HashMap::new(),
            was: HashMap::new(),
            alerts: HashMap::new(),
            told: HashMap::new(),
            always: false,
            quiet: QUIET,
            draft: DRAFT,
            wanted: std::cell::RefCell::new(None),
            effects: Vec::new(),
            remote: false,
            orphans: HashSet::new(),
        }
    }
}

impl Team {
    /// Whether `parent` has news of `child` it hasn't heard: a stop since it last did.
    fn unheard(&self, parent: &str, child: &str) -> bool {
        let stops = self.stops.get(child).copied().unwrap_or(0);
        let key = (parent.to_string(), child.to_string());
        stops > self.heard_by.get(&key).copied().unwrap_or(0)
    }

    /// `parent` has heard everything so far of `child`.
    fn heard_of(&mut self, parent: &str, child: &str) {
        let key = (parent.to_string(), child.to_string());
        let stops = self.stops.get(child).copied().unwrap_or(0);
        self.heard_by.insert(key.clone(), stops);
        let alerts = self.alerts.get(child).map_or(0, |(count, _)| *count);
        self.told.insert(key, alerts);
    }

    /// Notes what `child` did that its parent should hear.
    fn alert(&mut self, child: &str, text: String) {
        let alert = self.alerts.entry(child.to_string()).or_default();
        *alert = (alert.0 + 1, text);
    }

    /// A line for whoever holds the team to show.
    fn say(&mut self, text: String) {
        self.effects.push(Effect::Say(text));
    }

    /// What the team has left to do since this was last asked, in order.
    pub(crate) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Starts what `pending` holds, now the person has said yes or needn't: whoever holds the
    /// team is asked to start it, and the call waits on that, then on it being ready.
    fn begin(&mut self, pending: &mut Pending) {
        let Step::Consent(start) = &pending.step else {
            return;
        };
        let start = start.clone();
        self.gone.remove(&start.name);
        pending.until = Instant::now() + Duration::from_secs(team::READY_MOST);
        pending.step = Step::Launching(start.clone());
        self.effects.push(Effect::Launch(start));
    }

    /// How starting `name` went, as whoever holds the team started it: the call waiting on it
    /// goes on to wait for it to be ready, or hears why it didn't start.
    pub(crate) fn launched(
        &mut self,
        sessions: &mut [Session],
        name: &str,
        result: io::Result<()>,
    ) {
        let launching = |p: &Pending| matches!(&p.step, Step::Launching(s) if s.name == name);
        let Some(at) = self.pending.iter().position(launching) else {
            return;
        };
        let mut pending = self.pending.remove(at);
        let Step::Launching(start) = std::mem::replace(&mut pending.step, Step::Answered) else {
            return;
        };
        match result {
            Ok(()) => {
                let what = start.what();
                let which = start.which();
                self.say(format!(
                    "{} started {} ({what}){which}",
                    start.by, start.name
                ));
                // Its call was answered long ago: the agent that asked hears it here.
                if pending.late
                    && let Some(caller) = pending.caller.clone()
                {
                    let task = if start.task.is_some() {
                        ", with the task you gave it"
                    } else {
                        ""
                    };
                    let name = &start.name;
                    let text = format!(
                        "The person allowed starting {what} as {name}, which you asked for \
                         earlier; it's starting now{task}. Wait for it with cellix agent wait \
                         {name}, or send it work with cellix agent send {name}."
                    );
                    self.tell(caller, text);
                }
                // The work went in with the start itself, as its last argument: there's no
                // being ready to wait for, and nothing to type.
                if start.task_arg {
                    let mut out = json!({"name": start.name, "kind": start.kind, "started": true});
                    out["task_sent"] = json!(true);
                    if let Some(note) = &start.note {
                        out["note"] = json!(note);
                    }
                    answer(&pending.reply, Answer::ok(out));
                    return;
                }
                pending.step = Step::Ready {
                    name: start.name.clone(),
                    kind: start.kind.clone(),
                    task: start.task.clone(),
                    note: start.note.clone(),
                };
                if !self.progress(sessions, &mut pending) {
                    self.pending.push(pending);
                }
            }
            Err(e) => {
                let error = crate::hold::start_failed(&start.what(), &e);
                answer(&pending.reply, Answer::fail(code::FAILED, error));
            }
        }
    }

    /// Shows the card a folder's broker asks the person through this app, under `key`, on
    /// behalf of `caller`. Its answer goes to the broker (`take_card`), under the same key.
    pub(crate) fn show_card(
        &mut self,
        sessions: &mut [Session],
        key: &str,
        start: Start,
        caller: Option<String>,
    ) {
        let (reply, _) = std::sync::mpsc::channel();
        // The broker's number for it, which its answer carries back. A broker of before 0.39.2
        // numbers none: its card is shown, numbered 0, and answers nothing (`App::answer_consent`).
        let card = card_of_key(key).unwrap_or(0);
        // Asked again, as a window that comes is told what still asks, it's the same card, in
        // its place. Another asked for the same name is a card of its own.
        let same = |p: &Pending| {
            p.card == card && matches!(&p.step, Step::Consent(s) if s.name == start.name)
        };
        if let Some(shown) = self.asking.iter_mut().find(|p| same(p)) {
            shown.caller = caller;
            shown.step = Step::Consent(start);
            self.mark_cards(sessions);
            return;
        }
        // In the queue's order, by the number the broker gave it, whatever order it's told
        // of them in: the window's card in front is the broker's (0.39.2).
        let at = (self.asking.iter())
            .position(|p| p.card > card)
            .unwrap_or(self.asking.len());
        self.asking.insert(
            at,
            Pending {
                caller,
                reply,
                until: Instant::now() + CONSENT_WAIT,
                step: Step::Consent(start),
                note: false,
                late: false,
                card,
            },
        );
        self.mark_cards(sessions);
    }

    /// Takes the card in front, as the broker does once it took the answer: its key, as
    /// `Effect::Asking` named it. A window keeps its card until the broker says so
    /// (`Note::Unasked`), so only a test takes one by hand.
    #[cfg(test)]
    pub(crate) fn take_card(&mut self, sessions: &mut [Session]) -> Option<String> {
        let asked = self.asking.pop_front()?;
        self.mark_cards(sessions);
        asked.card_key()
    }

    /// The key of the card in front, as `Effect::Asking` named it.
    pub(crate) fn front_card(&self) -> Option<String> {
        self.asking.front()?.card_key()
    }

    /// The person's answer to the card under `key`, as a window sent it: taken only while that
    /// card is in front, the one every window shows first. An answer for another card, or one
    /// already answered, answers nothing (0.39.2).
    pub(crate) fn answer_card(
        &mut self,
        sessions: &mut [Session],
        key: &str,
        choice: &str,
    ) -> bool {
        if self.front_card().as_deref() != Some(key) {
            return false;
        }
        self.consent_answered(sessions, choice);
        true
    }

    /// Lets go of the card under `key`, which the broker no longer asks.
    pub(crate) fn drop_card(&mut self, sessions: &mut [Session], key: &str) {
        self.asking.retain(|p| p.card_key().as_deref() != Some(key));
        self.mark_cards(sessions);
    }

    /// The person's answer to the card in front: `Deny`, `Always Allow Here` or `Allow`.
    pub(crate) fn consent_answered(&mut self, sessions: &mut [Session], choice: &str) {
        let Some(mut asked) = self.asking.pop_front() else {
            return;
        };
        self.mark_cards(sessions);
        let Step::Consent(start) = &asked.step else {
            return;
        };
        self.effects
            .push(Effect::Answered(card_key(&start.name, asked.card)));
        if choice == "Deny" {
            let error = format!(
                "the person said no to starting {}; nothing was started",
                start.what()
            );
            answer(&asked.reply, Answer::fail(code::DENIED, error));
            let name = start.name.clone();
            if asked.late
                && let Some(caller) = &asked.caller
            {
                let text = format!(
                    "The person said no to starting {} as {name}, which you asked for earlier; \
                     nothing was started.",
                    start.what()
                );
                self.tell(caller.clone(), text);
            }
            self.say(format!("{name} wasn't started"));
            return;
        }
        if choice == "Always Allow Here" {
            self.always = true;
            self.effects.push(Effect::KeepAlways);
        }
        self.begin(&mut asked);
        if !self.progress(sessions, &mut asked) {
            self.pending.push(asked);
        }
    }
}

/// What kind of thing an agent asking the person wants, in a word or two, from what its hook
/// said: leave to run something, a plan to look at, or a question.
fn asked_for(detail: &str) -> &'static str {
    let lower = detail.to_lowercase();
    if detail == cellix_agent::hook::PLAN_WAITING {
        "a plan to review"
    } else if lower.contains("permission")
        || lower.starts_with("allow")
        || lower.contains("asks to run")
    {
        "permission"
    } else {
        "a question"
    }
}

/// What a parent is told of a child that can't tell it itself: it needs the person, it
/// stopped on an error, or it ended.
fn alert_of(name: &str, doing: &Doing) -> Option<String> {
    let read = format!("cellix agent read {name}");
    match doing {
        Doing::Asking(what) => Some(format!(
            "{name} needs you ({}). See: {read}",
            asked_for(what)
        )),
        Doing::Failed(why) => {
            let why = why.trim_start_matches("Stopped: ");
            Some(format!("{name} stopped on an error ({why}). See: {read}"))
        }
        Doing::Exited => Some(format!("{name} exited. Read: {read}")),
        _ => None,
    }
}

/// What a call to start `start` hears while the person hasn't answered: the ask stays, and
/// what they choose is typed into the agent that asked.
fn still_asking(start: &Start) -> String {
    format!(
        "the person hasn't answered yet whether {} may start as {}. The ask stays in Cellix, \
         where it shows as needing them, and nothing starts until they answer: if they allow \
         it, Cellix starts it and tells you here, and if they say no, Cellix tells you that. \
         Don't ask again; tell your user it waits for them in Cellix, and go on with what \
         doesn't need it",
        start.what(),
        start.name
    )
}

fn answer(reply: &Sender<String>, answer: Answer) {
    let _ = reply.send(answer.line());
}

/// Says which of the approved harness's roles `name` is, or that it's none, for this Cellix
/// and the next: beside its host's socket, apart from its notes. Anyone here may: the role is
/// a label for Manage harness and Give, and nothing an agent may do follows from it (#198).
pub(crate) fn set_role(
    sessions: &mut [Session],
    root: &Path,
    name: &str,
    role: Option<String>,
) -> Answer {
    let Some(index) = member_index(sessions, name) else {
        if terminal_index(sessions, name).is_some() {
            return not_yours(name);
        }
        return not_found(name);
    };
    if let Some(role) = &role {
        #[cfg(unix)]
        let checked = match crate::harness_revisions::roles::session_roles(root) {
            Some(roles) => roles.check(role),
            None => Err(no_harness(role, Some(name))),
        };
        #[cfg(not(unix))]
        let checked = Err::<(), _>(no_harness(role, Some(name)));
        if let Err(e) = checked {
            return Answer::fail(code::USAGE, e);
        }
    }
    #[cfg(not(unix))]
    let _ = root;
    if let Some(socket) = sessions[index].socket()
        && let Err(e) = crate::hold::set_role(socket, role.as_deref())
    {
        return Answer::fail(code::FAILED, format!("{name}'s role couldn't be kept: {e}"));
    }
    if let Some(member) = &mut sessions[index].member {
        member.role = role.clone();
    }
    Answer::ok(json!({"name": name, "role": role}))
}

/// Each member's role as its host keeps it (`hold::set_role`), read again. A link is kept only
/// beside the agent's host by whoever made it: the folder's broker, for every agent's `cellix
/// agent role`, or a window, for Link an agent… and the roles Team opens. Without this, a window
/// showed a link the broker made only once it joined the tab again, as after a restart, and a
/// page open all the while said nobody was the role (#198). True when one changed.
pub(crate) fn reread_roles(sessions: &mut [Session]) -> bool {
    let mut changed = false;
    // And whom the person put it under, which another window may have kept (to-do #250).
    for session in sessions.iter_mut().filter(|s| !s.exited) {
        let Some(kept) = session.socket().and_then(crate::hold::under_kept) else {
            continue;
        };
        if let Some(member) = &mut session.member
            && member.under != kept
        {
            member.under = kept;
            changed = true;
        }
    }
    // And how each lead is shown.
    for session in sessions.iter_mut().filter(|s| !s.exited) {
        let Some(kept) = session.socket().and_then(crate::hold::lead_kept) else {
            continue;
        };
        if let Some(member) = &mut session.member
            && member.lead != kept
        {
            member.lead = kept;
            changed = true;
        }
    }
    for session in sessions.iter_mut().filter(|s| !s.exited) {
        let Some(kept) = session.socket().and_then(crate::hold::role_kept) else {
            continue;
        };
        if let Some(member) = &mut session.member
            && member.role != kept
        {
            member.role = kept;
            changed = true;
        }
    }
    changed
}

/// Why `--role`, or `cellix agent role` for `name`, names nothing where no harness is approved
/// yet, and how to link it once one is: a lead asked to start the whole harness may ask before
/// the person approves it (#198).
fn no_harness(role: &str, name: Option<&str>) -> String {
    let said = format!("this workspace has no harness approved yet, so no role {role}");
    match name {
        Some(name) => format!(
            "{said}: once it's approved, link it with `cellix agent role {name} {role}`, or the \
             person can, with Link an agent… on Manage harness"
        ),
        None => format!(
            "{said}: start it without --role, and once it's approved, link it with `cellix \
             agent role NAME {role}`"
        ),
    }
}

/// The person's own terminals in the side pane, by the names agents read them by: "terminal",
/// then "terminal-2" and on, in the order of their tabs, a name a member has passed over. An
/// agent can list them and read what they show, as the person sees it; it can't type in one,
/// which would run commands as the person, outside what its own tools ask leave for. From the
/// user: "Agent cannot access the terminal from cellix", when a Terminal tab had no name.
pub(crate) fn terminal_names(sessions: &[Session]) -> Vec<(usize, String)> {
    let mut names = Vec::new();
    let mut count = 0;
    let shells = sessions.iter().enumerate().filter(|(_, s)| {
        s.member.is_none() && !s.browser && !s.exited && s.name == crate::agents::SHELL.0
    });
    for (index, _) in shells {
        loop {
            count += 1;
            let name = match count {
                1 => "terminal".to_string(),
                _ => format!("terminal-{count}"),
            };
            if member_index(sessions, &name).is_none() {
                names.push((index, name));
                break;
            }
        }
    }
    names
}

/// The terminal called `name`, by its place among the sessions.
fn terminal_index(sessions: &[Session], name: &str) -> Option<usize> {
    let names = terminal_names(sessions).into_iter();
    names
        .into_iter()
        .find(|(_, n)| n == name)
        .map(|(index, _)| index)
}

/// Refuses typing in, or stopping, one of the person's terminals.
/// What an agent is told when it asks to stop something an earlier Cellix left running: only
/// the person stops that, asked first.
fn left_earlier(name: &str) -> Answer {
    Answer::fail(
        code::USAGE,
        format!(
            "{name} was left running by an earlier Cellix, so only the person can stop it: ask \
             them to close its tab"
        ),
    )
}

fn not_yours(name: &str) -> Answer {
    Answer::fail(
        code::USAGE,
        format!(
            "{name} is the person's own terminal: read it with cellix agent read {name}, but \
             don't type in it. Run commands with your own tools, or start one the person can \
             watch with cellix agent run --name <name> <command>"
        ),
    )
}

/// What a session shows, its last `keep` lines with the blank ones under them dropped.
fn screen_of(session: &Session, keep: usize) -> Value {
    let mut screen = session.lines();
    while screen.last().is_some_and(|l| l.trim().is_empty()) {
        screen.pop();
    }
    Value::String(screen[screen.len().saturating_sub(keep)..].join("\n"))
}

fn not_found(name: &str) -> Answer {
    Answer::fail(
        code::NOT_FOUND,
        format!("no agent here is called {name}; cellix agent ls lists them"),
    )
}

/// A program's name as it can stand in an agent's: lowercase, with what isn't a letter or
/// digit made a dash.
fn name_part(program: &str) -> String {
    let base = Path::new(program)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("command");
    let mut part: String = base
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .take(24)
        .collect();
    if !part.starts_with(|c: char| c.is_ascii_lowercase()) {
        part.insert(0, 'p');
    }
    part
}
impl Team {
    /// A name for a new member of `base`'s kind no session here has, nor any that closed.
    pub(crate) fn free_name(&self, sessions: &[Session], base: &str) -> String {
        let taken = |name: &str| {
            member_index(sessions, name).is_some()
                || self.gone.contains_key(name)
                || awaited_parent(sessions, name)
        };
        (1..)
            .map(|n| format!("{base}-{n}"))
            .find(|name| !taken(name))
            .expect("a free number")
    }

    /// What a session about to start is among the agents here: a name for others to reach it
    /// by, and its kind. Shells and the browser are nobody's to message.
    pub(crate) fn member_for(
        &self,
        sessions: &[Session],
        display: &str,
        argv: &[String],
    ) -> Option<Member> {
        if display == crate::agents::SHELL.0 {
            return None;
        }
        let kind = match crate::agents::program_of(display) {
            Some(program) => program.to_string(),
            None => team::kind_of(argv.first().map_or("", String::as_str)).to_string(),
        };
        let base = match kind.as_str() {
            "command" => name_part(argv.first().map_or("command", String::as_str)),
            agent => agent.to_string(),
        };
        // A name asked for, as the reviewer's, when it's free; numbered after it when not.
        // One a running agent's parent may still have is taken too, as by any other way of
        // naming (Codex's 0efc280e review, 3).
        let free = |name: &str| {
            member_index(sessions, name).is_none()
                && !self.gone.contains_key(name)
                && !awaited_parent(sessions, name)
        };
        let name = match self.wanted.take() {
            Some(wanted) if free(&wanted) => wanted,
            Some(wanted) => self.free_name(sessions, &wanted),
            None => self.free_name(sessions, &base),
        };
        Some(Member {
            name,
            kind,
            parent: None,
            outlive: false,
            away: None,
            role: None,
            parent_key: None,
            formerly: Vec::new(),
            under: None,
            lead: Default::default(),
        })
    }

    /// Takes in what an agent's hooks said, for the session it runs in: by the name Cellix
    /// gave that session, and only from the session's own program, not another agent it ran.
    pub(crate) fn heard_from(&mut self, sessions: &mut [Session], event: &AgentEvent) {
        if event.name.is_empty() {
            return;
        }
        let Some(index) = member_index(sessions, &event.name) else {
            return;
        };
        // Its own process, or one that process started itself: a wrapper such as a company's
        // `claude` script runs the agent as its child, and the agent's hooks name that child.
        // One started by an agent it ran, with a shell between, is another agent's news.
        let own = sessions[index].program_pid();
        if let (Some(said), Some(own)) = (event.pid, own)
            && said != own
            && crate::hold::parent_of(said) != Some(own)
        {
            return;
        }
        learn_kind(sessions, index, &event.agent);
        self.count_turn(&event.name, &event.state);
        self.heard
            .insert(event.name.clone(), (event.clone(), Instant::now()));
        self.look_at(sessions, index);
    }

    /// Counts a turn over where `name` said it was working and now says it isn't. A question
    /// mid-turn is still the turn.
    fn count_turn(&mut self, name: &str, state: &AgentState) {
        match state {
            AgentState::Working => {
                self.on_turn.insert(name.to_string());
            }
            AgentState::NeedsYou => {}
            AgentState::Idle | AgentState::Ended => {
                if self.on_turn.remove(name) {
                    *self.turns.entry(name.to_string()).or_default() += 1;
                }
            }
        }
    }

    /// Takes in what the program in tab `index` said of itself (OSC 7501), as its hooks' word
    /// would be: `clear` takes back what it said.
    pub(crate) fn heard_report(
        &mut self,
        sessions: &mut [Session],
        index: usize,
        event: &AgentEvent,
        clear: bool,
    ) {
        let Some(name) = sessions[index].called().map(str::to_string) else {
            return;
        };
        if clear {
            self.heard.remove(&name);
            return;
        }
        learn_kind(sessions, index, &event.agent);
        let said = AgentEvent {
            name: name.clone(),
            ..event.clone()
        };
        self.count_turn(&name, &said.state);
        self.heard.insert(name, (said, Instant::now()));
        self.look_at(sessions, index);
    }

    /// Notes what has changed in what the member in tab `index` is doing since the last look:
    /// a stop from working, and asking, failing or ending, each news for its parent once each
    /// time it happens. Looked at as each report comes, so two in a row are both seen.
    fn look_at(&mut self, sessions: &[Session], index: usize) {
        let Some(name) = sessions[index].called().map(str::to_string) else {
            return;
        };
        let doing = self.doing(sessions, index);
        let working = doing.working();
        if self.was_working.insert(name.clone(), working) == Some(true) && !working {
            *self.stops.entry(name.clone()).or_default() += 1;
        }
        let word = doing.word();
        if self.was.insert(name.clone(), word) != Some(word)
            && let Some(text) = alert_of(&name, &doing)
        {
            self.alert(&name, text);
        }
    }

    /// What the agent in tab `index` is doing.
    pub(crate) fn doing(&self, sessions: &[Session], index: usize) -> Doing {
        let Some(session) = sessions.get(index) else {
            return Doing::Exited;
        };
        if session.exited {
            return Doing::Exited;
        }
        let Some(member) = &session.member else {
            return Doing::Running;
        };
        let heard = self.heard.get(&member.name);
        // A message just went in: it's taking it until it says otherwise.
        if let Some(at) = session.prompted
            && at.elapsed() < TAKING
            && heard.is_none_or(|(_, when)| *when < at)
        {
            return Doing::Working;
        }
        match heard {
            Some((event, _)) => match event.state {
                AgentState::Working => Doing::Working,
                AgentState::NeedsYou => Doing::Asking(event.detail.clone()),
                AgentState::Idle if event.detail.starts_with("Stopped") => {
                    Doing::Failed(event.detail.clone())
                }
                AgentState::Idle => Doing::Done(event.detail.clone()),
                AgentState::Ended => Doing::Exited,
            },
            // An agent that hasn't said it's up after the longest a start waits for it has no
            // hooks to say anything with.
            None if member.kind == "command" => Doing::Running,
            None if session.born.elapsed() > Duration::from_secs(team::READY_MOST) => {
                Doing::Running
            }
            None => Doing::Starting,
        }
    }

    /// Answers a call from `cellix agent`, at once or once it can.
    pub(crate) fn team_call(
        &mut self,
        sessions: &mut [Session],
        root: &Path,
        asked: Asked,
        reply: Sender<String>,
    ) {
        let Asked { from, call } = asked;
        let caller =
            caller_index(sessions, &from).and_then(|i| sessions[i].called().map(str::to_string));
        let pending = |step, until| Pending {
            caller: caller.clone(),
            reply: reply.clone(),
            until,
            step,
            note: false,
            late: false,
            card: 0,
        };
        match call {
            Call::Ls => answer(&reply, Answer::ok(self.team_list(sessions))),
            Call::Role { name, role } => answer(&reply, set_role(sessions, root, &name, role)),
            Call::Read { name, lines } => {
                let read = self.team_read(sessions, &name, lines, &caller);
                answer(&reply, read);
            }
            Call::Stop { name } if terminal_index(sessions, &name).is_some() => {
                answer(&reply, not_yours(&name));
            }
            Call::Stop { name } => match member_index(sessions, &name) {
                Some(index) => {
                    // Left by an earlier Cellix, it runs on: only the person stops it,
                    // closing its tab (`Session::runs_on`).
                    if sessions[index].stop() {
                        let by = caller.as_deref().unwrap_or("an agent");
                        self.say(format!("{name} was stopped by {by}"));
                        answer(&reply, Answer::ok(json!({"stopped": name})));
                    } else {
                        answer(&reply, left_earlier(&name));
                    }
                }
                None => answer(&reply, not_found(&name)),
            },
            Call::Send {
                name,
                text,
                wait,
                force,
                timeout,
            } => {
                let Some(index) = member_index(sessions, &name) else {
                    if terminal_index(sessions, &name).is_some() {
                        return answer(&reply, not_yours(&name));
                    }
                    return answer(&reply, not_found(&name));
                };
                if sessions[index].exited {
                    let error = format!(
                        "{name} has ended; read what it said with cellix agent read {name}"
                    );
                    return answer(&reply, Answer::fail(code::FAILED, error));
                }
                if caller.as_deref() == Some(name.as_str()) {
                    let error = "an agent can't send to itself";
                    return answer(&reply, Answer::fail(code::USAGE, error));
                }
                // Before it's wrapped for the agent, which says whose it is and isn't blank.
                if let Some(refused) = refuse_blank(&text) {
                    return answer(&reply, refused);
                }
                let text = as_sent(sessions, &caller, index, &text);
                let then = if wait {
                    Then::Wait
                } else {
                    Then::Reply(json!({"sent": name}))
                };
                let step = Step::Message {
                    name,
                    text,
                    force,
                    stage: Stage::New,
                    then,
                };
                let until = Instant::now() + Duration::from_secs(timeout);
                let mut sending = pending(step, until);
                if !self.progress(sessions, &mut sending) {
                    self.pending.push(sending);
                }
            }
            Call::Wait {
                name,
                children,
                timeout,
            } => {
                let on = match (name, children) {
                    (Some(name), _) => {
                        let known = member_index(sessions, &name).is_some()
                            || self.gone.contains_key(&name);
                        if !known {
                            return answer(&reply, not_found(&name));
                        }
                        On::One(name)
                    }
                    (None, Some(children)) => {
                        if caller.is_none() {
                            let error = "only an agent Cellix started has children to wait for";
                            return answer(&reply, Answer::fail(code::USAGE, error));
                        }
                        On::Children(children)
                    }
                    (None, None) => {
                        return answer(&reply, Answer::fail(code::USAGE, team::usage()));
                    }
                };
                let step = Step::Wait {
                    on,
                    messages: self.messages_of(&caller),
                    sent: None,
                };
                let until = Instant::now() + Duration::from_secs(timeout);
                let mut waiting = pending(step, until);
                // Already not working: that's the answer.
                if !self.progress(sessions, &mut waiting) {
                    self.pending.push(waiting);
                }
            }
            Call::Run {
                name,
                cwd,
                program,
                task,
                task_arg,
                outlive_parent,
                env,
                role,
            } => {
                let planned = self.plan_start(
                    sessions,
                    root,
                    name,
                    &cwd,
                    program,
                    task,
                    task_arg,
                    outlive_parent,
                    role,
                    &from,
                );
                let mut start = match planned {
                    Ok(start) => start,
                    Err(refused) => return answer(&reply, refused),
                };
                start.env = team::started_with(env);
                // The person is asked the first time an agent starts another here.
                let agent_asks = match caller_index(sessions, &from) {
                    Some(index) => sessions[index].member.is_some(),
                    None => from.agent,
                };
                if agent_asks && !self.always {
                    // Asked again while the first still waits on the person: the same card,
                    // whose answer is typed into the agent, and both calls hear so.
                    let same = |p: &Pending| {
                        p.caller == caller
                            && matches!(&p.step, Step::Consent(s) if s.name == start.name)
                    };
                    if let Some(asked) = self.asking.iter_mut().find(|p| same(p)) {
                        let error = still_asking(&start);
                        if !asked.late {
                            answer(&asked.reply, Answer::fail(code::DENIED, error.clone()));
                            asked.late = true;
                        }
                        answer(&reply, Answer::fail(code::DENIED, error));
                        return;
                    }
                    // It waits with what else waits for the person, so it reaches them as a
                    // notification when Cellix isn't in front, or this workspace isn't.
                    let parent = caller_index(sessions, &from).map(|i| sessions[i].name.clone());
                    let asker = caller.clone();
                    let starting = start.clone();
                    // Its number, minted here, where it's queued: the card and its answer
                    // carry it, and the answer is compared with it at the front (0.39.2).
                    let card = next_card();
                    self.effects.push(Effect::Asking {
                        key: card_key(&start.name, card),
                        title: format!("{} wants to start {}", start.by, start.what()),
                        // Which one, by its tab's name, on the quiet line under it.
                        detail: match &start.tab {
                            Some(tab) => format!("{tab} · Allow or deny it in the card"),
                            None => "Allow or deny it in the card".to_string(),
                        },
                        session: parent.unwrap_or_default(),
                        caller: asker,
                        start: starting,
                    });
                    let until = Instant::now() + CONSENT_WAIT;
                    let mut asked = pending(Step::Consent(start), until);
                    asked.card = card;
                    self.asking.push_back(asked);
                    self.mark_cards(sessions);
                    return;
                }
                let mut started = pending(Step::Consent(start), Instant::now());
                self.begin(&mut started);
                if !self.progress(sessions, &mut started) {
                    self.pending.push(started);
                }
            }
        }
    }

    /// Refuses to type into an agent that's asking the person something, since what's typed
    /// would answer it, unless forced.
    fn refuse_asking(
        &self,
        sessions: &[Session],
        index: usize,
        name: &str,
        force: bool,
    ) -> Option<Answer> {
        let Doing::Asking(what) = self.doing(sessions, index) else {
            return None;
        };
        if force {
            return None;
        }
        let what = if what.is_empty() {
            "something".to_string()
        } else {
            what
        };
        let error = format!(
            "{name} is still asking the person: {what}. Nothing was typed, since it would \
             answer that. Leave the answer to them; send again once they have, or read it \
             with cellix agent read {name}"
        );
        let out = json!({"name": name, "state": "asking", "detail": what});
        Some(Answer::fail(code::ASKING, error).with(out))
    }

    /// Checks a run and works out what it starts, without starting anything.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plan_start(
        &self,
        sessions: &[Session],
        root: &Path,
        name: Option<String>,
        cwd: &str,
        program: Vec<String>,
        task: Option<String>,
        task_arg: bool,
        outlive: bool,
        role: Option<String>,
        from: &Caller,
    ) -> Result<Start, Answer> {
        let Ok(folder) = dunce::canonicalize(cwd)
            .map_err(|_| ())
            .and_then(|f| if f.is_dir() { Ok(f) } else { Err(()) })
        else {
            return Err(Answer::fail(code::USAGE, format!("{cwd} isn't a folder")));
        };
        let Some(first) = program.first() else {
            return Err(Answer::fail(code::USAGE, "run needs a program"));
        };
        let kind = team::kind_of(first).to_string();
        // A role named is one of the approved harness's, and never its lead: the role is a
        // label for Manage harness and Give, so naming the lead's would give nothing but a
        // second agent shown as the lead (#198).
        #[cfg(unix)]
        let roles = crate::harness_revisions::roles::session_roles(root);
        #[cfg(unix)]
        if let Some(role) = &role {
            let checked = match &roles {
                Some(roles) => roles.check(role),
                None => Err(no_harness(role, None)),
            };
            checked.map_err(|e| Answer::fail(code::USAGE, e))?;
        }
        #[cfg(not(unix))]
        if let Some(role) = &role {
            return Err(Answer::fail(code::USAGE, no_harness(role, None)));
        }
        let name = match name {
            Some(name) if member_index(sessions, &name).is_some() => {
                let error = format!("an agent here is already called {name}: give another --name");
                return Err(Answer::fail(code::USAGE, error));
            }
            Some(name) if awaited_parent(sessions, &name) => {
                let error = format!(
                    "{name} started agents here that still run, and may still run itself: give \
                     another --name"
                );
                return Err(Answer::fail(code::USAGE, error));
            }
            Some(name) => name,
            None if kind == "command" => self.free_name(sessions, &name_part(first)),
            None => self.free_name(sessions, &kind),
        };
        let caller = caller_index(sessions, from);
        // A caller that has put its name aside (`env -u CELLIX_NAME cellix agent run …`)
        // starts an agent of the person's, with a tab of its own: its session still found it
        // by where it's held, and it was recorded as the parent all the same (to-do #128).
        let parent = (caller.filter(|_| from.name.is_some()))
            .and_then(|i| sessions[i].called().map(str::to_string));
        let someone = if from.agent { "An agent" } else { "You" };
        // The person knows an agent by what it is, the sentence's subject, and which one by its
        // tab's name as the tab shows it, said after the sentence (`Start::tab`).
        let tab = caller.filter(|_| parent.is_some());
        let by = tab.map_or_else(|| someone.to_string(), |i| sessions[i].name.clone());
        let tab = tab
            .and_then(|i| crate::dock::names_of(sessions).into_iter().nth(i))
            .map(|(shown, _)| shown)
            .filter(|shown| *shown != by);
        let place = place_of(root, &folder);
        // A task that goes in as an argument is tagged as a typed one is when an agent asked
        // for it, so the agent it starts knows it came as a report.
        let task = task.map(|text| match caller.and_then(|i| sessions[i].called()) {
            Some(sender) if task_arg => team::tagged(sender, &text),
            _ => text,
        });
        // A role's agent with no task of its own is given its role's words, as Team's Open
        // gives them.
        #[cfg(unix)]
        let task = match (&role, task) {
            (Some(stem), None) if kind != "command" => {
                crate::harness_revisions::roles::role_words(root, stem)
            }
            (_, task) => task,
        };
        // An agent that starts another with no role, where the harness has roles, is told
        // them on this same call, so it can say which this is (#198).
        #[cfg(not(unix))]
        let note = None;
        #[cfg(unix)]
        let note = (roles.as_ref())
            .filter(|r| role.is_none() && from.agent && kind != "command" && !r.roles.is_empty())
            .map(|r| {
                format!(
                    "This workspace's harness has roles: {}. If {name} is one of them, say \
                     which with `cellix agent role {name} ROLE`, so Manage harness and Give \
                     show it as that role; start a role with --role ROLE.",
                    r.listed()
                )
            });
        Ok(Start {
            name,
            kind,
            program,
            folder,
            task,
            task_arg,
            by,
            tab,
            parent,
            outlive,
            place,
            env: Vec::new(),
            role,
            note,
        })
    }

    /// Moves `pending` on as far as it can go now. Returns whether it's answered.
    fn progress(&mut self, sessions: &mut [Session], pending: &mut Pending) -> bool {
        let step = std::mem::replace(&mut pending.step, Step::Answered);
        match self.advance(sessions, pending, step) {
            Some(next) => {
                pending.step = next;
                false
            }
            None => true,
        }
    }

    /// One step of a call: what it waits on next, or None once it's answered.
    fn advance(
        &mut self,
        sessions: &mut [Session],
        pending: &mut Pending,
        step: Step,
    ) -> Option<Step> {
        match step {
            Step::Answered => None,
            Step::Consent(start) => Some(Step::Consent(start)),
            Step::Launching(start) => {
                if Instant::now() < pending.until {
                    return Some(Step::Launching(start));
                }
                let error = format!("could not start {}: nothing started it", start.what());
                answer(&pending.reply, Answer::fail(code::FAILED, error));
                None
            }
            Step::Ready {
                name,
                kind,
                task,
                note,
            } => self.ready(sessions, pending, name, kind, task, note),
            Step::Message {
                name,
                text,
                force,
                stage,
                then,
            } => self.type_message(sessions, pending, (name, text, force, stage), then),
            Step::Wait { on, messages, sent } => {
                if self.messages_of(&pending.caller) > messages {
                    let note = "a message came for you: it's your next input";
                    let out = json!({"reason": "message", "note": note});
                    answer(&pending.reply, Answer::ok(out));
                    return None;
                }
                let result = match &on {
                    On::One(name) => self.stopped_one(sessions, name, sent),
                    On::Children(children) => {
                        let caller = pending.caller.clone();
                        self.stopped_children(sessions, caller.as_deref(), *children)
                    }
                };
                if let Some(result) = result {
                    answer(&pending.reply, result);
                    return None;
                }
                if Instant::now() >= pending.until {
                    let what = match &on {
                        On::One(name) => format!("cellix agent wait {name}"),
                        On::Children(Children::All) => "cellix agent wait --children all".into(),
                        On::Children(Children::Any) => "cellix agent wait --children any".into(),
                    };
                    let error = format!("still working; wait again: {what}");
                    let out = json!({"reason": "timeout", "state": "working"});
                    answer(
                        &pending.reply,
                        Answer::fail(code::STILL_WORKING, error).with(out),
                    );
                    return None;
                }
                Some(Step::Wait { on, messages, sent })
            }
        }
    }

    /// A message on its way in: held while the person types there, refused while the agent
    /// asks them something, pasted, and entered a moment later.
    fn type_message(
        &mut self,
        sessions: &mut [Session],
        pending: &mut Pending,
        (name, text, force, stage): (String, String, bool, Stage),
        then: Then,
    ) -> Option<Step> {
        // Its Enter goes to the session its text went to, never to another that has its name by
        // now, and nothing goes to one that has ended.
        let index = match &stage {
            Stage::New => member_index(sessions, &name),
            Stage::Waits { session, .. } | Stage::Typed { session, .. } => {
                sessions.iter().position(|s| s.local_id == *session)
            }
        };
        let Some(index) = index.filter(|index| !sessions[*index].exited) else {
            let error = match stage {
                Stage::Typed { session, .. } => {
                    self.entering.remove(&session);
                    format!("{name} closed before the message was entered")
                }
                _ => format!("{name} closed before the message went in"),
            };
            answer(&pending.reply, Answer::fail(code::FAILED, error));
            return None;
        };
        let id = sessions[index].local_id;
        let (quiet, draft) = (self.quiet, self.draft);
        let Stage::Typed { at, .. } = stage else {
            if let Some(refused) = refuse_blank(&text) {
                answer(&pending.reply, refused);
                return None;
            }
            let cuts = self.cuts.get(&id).copied().unwrap_or(0);
            if matches!(stage, Stage::Waits { cuts: before, .. } if before != cuts) {
                let error = format!(
                    "{name} has the text of the message before this one but not its Enter, so \
                     nothing was typed: press Enter there, then send again"
                );
                answer(&pending.reply, Answer::fail(code::FAILED, error));
                return None;
            }
            // Held while the agent asks the person something, since what's typed would answer
            // it: a helper's report to a lead waiting on leave to run a command arrives once
            // they've answered. Refused if they haven't by the send's deadline.
            if let Some(refused) = self.refuse_asking(sessions, index, &name, force) {
                if Instant::now() < pending.until {
                    let step = Step::Message {
                        name,
                        text,
                        force,
                        stage,
                        then,
                    };
                    return Some(step);
                }
                answer(&pending.reply, refused);
                return None;
            }
            // Another's Enter is to come. One that waited for that has its deadline looked at
            // again as its turn comes, however soon that is.
            let taken = self.entering.contains(&id);
            let waited = matches!(stage, Stage::Waits { .. });
            if (taken || waited) && Instant::now() >= pending.until {
                let error = format!(
                    "{name} was being sent another message until the time was up, so nothing was \
                     typed; try again later"
                );
                answer(&pending.reply, Answer::fail(code::FAILED, error));
                return None;
            }
            let session = &mut sessions[index];
            let stage = if taken {
                match stage {
                    Stage::New => Stage::Waits { session: id, cuts },
                    waits => waits,
                }
            } else if session.typed.hold(quiet, draft).is_zero() {
                if let Err(why) = session.deliver(&text) {
                    let error = format!("{}; try again later", why.said(&name));
                    answer(&pending.reply, Answer::fail(code::FAILED, error));
                    return None;
                }
                self.entering.insert(id);
                Stage::Typed {
                    session: id,
                    at: Instant::now(),
                }
            } else if Instant::now() >= pending.until {
                let error = format!(
                    "the person kept typing in {name}, so nothing was typed; try again later"
                );
                answer(&pending.reply, Answer::fail(code::FAILED, error));
                return None;
            } else {
                stage
            };
            let step = Step::Message {
                name,
                text,
                force,
                stage,
                then,
            };
            return Some(step);
        };
        if at.elapsed() < ENTER_GAP {
            let step = Step::Message {
                name,
                text,
                force,
                stage,
                then,
            };
            return Some(step);
        }
        self.entering.remove(&id);
        if let Err(why) = sessions[index].submit() {
            *self.cuts.entry(id).or_default() += 1;
            answer(&pending.reply, Answer::fail(code::FAILED, why.said(&name)));
            return None;
        }
        *self.messages.entry(name.clone()).or_default() += 1;
        match then {
            Then::Reply(out) => {
                answer(&pending.reply, Answer::ok(out));
                None
            }
            Then::Wait => {
                let wait = Step::Wait {
                    on: On::One(name),
                    messages: self.messages_of(&pending.caller),
                    sent: Some(Instant::now()),
                };
                self.advance(sessions, pending, wait)
            }
        }
    }

    /// How many messages Cellix has typed into the caller's own session.
    fn messages_of(&self, caller: &Option<String>) -> u64 {
        let count = caller.as_ref().and_then(|c| self.messages.get(c));
        count.copied().unwrap_or(0)
    }

    /// A started agent waiting to be ready for its task.
    fn ready(
        &mut self,
        sessions: &mut [Session],
        pending: &mut Pending,
        name: String,
        kind: String,
        task: Option<String>,
        note: Option<String>,
    ) -> Option<Step> {
        let Some(index) = member_index(sessions, &name) else {
            let error = format!("{name} closed as it started");
            answer(&pending.reply, Answer::fail(code::FAILED, error));
            return None;
        };
        // What its hooks have said it is by now, as a wrapper of a known agent is.
        let kind = match &sessions[index].member {
            Some(member) => member.kind.clone(),
            None => kind,
        };
        let mut started = json!({"name": name, "kind": kind, "started": true});
        if let Some(note) = &note {
            started["note"] = json!(note);
        }
        let not_sent = || {
            let mut out = started.clone();
            out["task_sent"] = json!(false);
            out
        };
        let session = &sessions[index];
        if session.exited {
            let said = session
                .lines()
                .into_iter()
                .rev()
                .find(|l| !l.trim().is_empty());
            let said = said.map(|l| format!(": {}", l.trim())).unwrap_or_default();
            let error = format!("{name} ended as it started{said}");
            answer(
                &pending.reply,
                Answer::fail(code::FAILED, error).with(started),
            );
            return None;
        }
        let ready = match self.doing(sessions, index) {
            Doing::Asking(what) => {
                let error = format!(
                    "{name} started and is asking the person something first ({what}). Its task \
                     wasn't typed in; once they've answered, cellix agent send {name} <task>"
                );
                let out = if task.is_some() { not_sent() } else { started };
                answer(&pending.reply, Answer::fail(code::ASKING, error).with(out));
                return None;
            }
            // An agent says when it's ready; anything else is, once its output has stopped a
            // moment.
            Doing::Starting => false,
            Doing::Running => kind == "command" && session.settled(SETTLED),
            _ => true,
        };
        if !ready {
            if Instant::now() < pending.until {
                return Some(Step::Ready {
                    name,
                    kind,
                    task,
                    note,
                });
            }
            let display = crate::agents::display_name(&kind);
            let note = format!(
                "{name} hasn't said it's ready after {} seconds, so its task wasn't typed in. It \
                 may be asking the person something, such as whether to trust this folder, or \
                 {display}'s Cellix hooks aren't on. Read it with cellix agent read {name} \
                 before sending the task",
                team::READY_MOST
            );
            let out = if task.is_some() { not_sent() } else { started };
            answer(&pending.reply, Answer::ok(out).noting(note));
            return None;
        }
        let Some(task) = task else {
            answer(&pending.reply, Answer::ok(started));
            return None;
        };
        let mut out = started;
        out["task_sent"] = json!(true);
        let text = match &pending.caller {
            Some(sender) if kind != "command" => team::tagged(sender, &task),
            _ => task,
        };
        pending.until = Instant::now() + self.draft + TAKING;
        let message = (name, text, false, Stage::New);
        self.type_message(sessions, pending, message, Then::Reply(out))
    }

    /// The answer to a wait on one agent, once it has stopped working.
    fn stopped_one(
        &self,
        sessions: &[Session],
        name: &str,
        sent: Option<Instant>,
    ) -> Option<Answer> {
        let Some(index) = member_index(sessions, name) else {
            // Its tab closed: it ended, or the person closed it.
            let closed = self.gone.get(name).is_some_and(|g| !g.exited);
            let state = if closed { "closed" } else { "exited" };
            let out = json!({"name": name, "state": state, "reason": "exit"});
            return Some(Answer::ok(out));
        };
        let doing = self.doing(sessions, index);
        if let Some(sent) = sent {
            // After a send, its last word is from before it. One that says nothing of
            // itself is working until it ends.
            let heard = self.heard.get(name).map(|(_, when)| *when);
            let since = heard.is_some_and(|when| when > sent);
            if !since && doing != Doing::Exited {
                if doing == Doing::Running || sent.elapsed() < TAKING {
                    return None;
                }
                return Some(Answer::ok(json!({
                    "name": name,
                    "state": doing.word(),
                    "reason": "not_started",
                    "note": "it didn't start working on the message; read it before sending again",
                })));
            }
        }
        (!doing.working()).then(|| {
            Answer::ok(json!({
                "name": name,
                "state": doing.word(),
                "detail": doing.detail(),
                "reason": if doing == Doing::Exited { "exit" } else { "status" },
            }))
        })
    }

    /// The caller's children: each one's name and what it's doing.
    pub(crate) fn children_of(&self, sessions: &[Session], parent: &str) -> Vec<(String, Doing)> {
        let Some(parent) = member_index(sessions, parent) else {
            return Vec::new();
        };
        let mine = (0..sessions.len()).filter(|i| parent_index(sessions, *i) == Some(parent));
        mine.filter_map(|i| Some((sessions[i].called()?.to_string(), self.doing(sessions, i))))
            .collect()
    }

    /// The answer to a wait on the caller's children, once it's over: with `all`, when none
    /// is working; with `any`, when one has stopped since the caller last heard of it.
    fn stopped_children(
        &mut self,
        sessions: &[Session],
        caller: Option<&str>,
        children: Children,
    ) -> Option<Answer> {
        let caller = caller?;
        let mine = self.children_of(sessions, caller);
        let news = mine
            .iter()
            .any(|(name, doing)| !doing.working() && self.unheard(caller, name));
        let none_working = mine.iter().all(|(_, d)| !d.working());
        let over = match children {
            Children::All => none_working,
            Children::Any => news || none_working,
        };
        if !over {
            return None;
        }
        for (name, _) in &mine {
            self.heard_of(caller, name);
        }
        let each: Value = mine
            .iter()
            .map(|(name, doing)| {
                json!({"name": name, "state": doing.word(), "detail": doing.detail()})
            })
            .collect();
        Some(Answer::ok(json!({"reason": "children", "children": each})))
    }

    /// `cellix agent ls`: every agent here, with what it's doing.
    pub(crate) fn team_list(&self, sessions: &[Session]) -> Value {
        let list = sessions.iter().enumerate().filter_map(|(index, session)| {
            let member = session.member.as_ref()?;
            let doing = self.doing(sessions, index);
            Some(json!({
                "name": member.name,
                "kind": member.kind,
                "state": doing.word(),
                "detail": doing.detail(),
                // The agent it stands under now, by the name it goes by now (#199).
                "parent": parent_index(sessions, index).and_then(|i| sessions[i].called()),
                // The harness role it is, as Manage harness shows it: a label (#198).
                "role": member.role,
            }))
        });
        // The person's terminals, to read: running what's in front of the shell, or idle at
        // its prompt.
        let terminals = terminal_names(sessions).into_iter().map(|(index, name)| {
            let running = sessions[index].running_program();
            json!({
                "name": name,
                "kind": "terminal",
                "state": if running.is_some() { "running" } else { "idle" },
                "detail": running.map_or_else(|| sessions[index].label(), str::to_string),
                "parent": Value::Null,
            })
        });
        list.chain(terminals).collect()
    }

    /// `cellix agent read`: what it last said, from its transcript, or else its screen.
    fn team_read(
        &mut self,
        sessions: &[Session],
        name: &str,
        lines: Option<usize>,
        caller: &Option<String>,
    ) -> Answer {
        // What it says now is all its parent needs to hear of it.
        if let Some(caller) = caller {
            self.heard_of(caller, name);
        }
        let last = |text: String| -> Value {
            let all: Vec<&str> = text.lines().collect();
            let keep = lines.unwrap_or(all.len());
            Value::String(all[all.len().saturating_sub(keep)..].join("\n"))
        };
        let keep = lines.unwrap_or(SCREEN_LINES);
        if member_index(sessions, name).is_none()
            && let Some(index) = terminal_index(sessions, name)
        {
            return Answer::ok(screen_of(&sessions[index], keep));
        }
        let Some(index) = member_index(sessions, name) else {
            let Some(gone) = self.gone.get(name) else {
                return not_found(name);
            };
            let reply = gone
                .transcript
                .as_deref()
                .and_then(|path| crate::transcript::read(path).ok())
                .and_then(|t| t.last_reply());
            return Answer::ok(match reply {
                Some(reply) => last(reply),
                None => {
                    let shown = &gone.lines[gone.lines.len().saturating_sub(keep)..];
                    Value::String(shown.join("\n"))
                }
            });
        };
        let said = self
            .heard
            .get(name)
            .map(|(e, _)| PathBuf::from(&e.transcript))
            .filter(|p| p.is_file())
            // Where its agent keeps it, as the tab found it.
            .or_else(|| {
                sessions[index]
                    .transcript
                    .as_ref()
                    .map(|(_, path)| path.clone())
            });
        let reply = said
            .and_then(|path| crate::transcript::read(&path).ok())
            .and_then(|t| t.last_reply());
        if let Some(reply) = reply {
            return Answer::ok(last(reply));
        }
        Answer::ok(screen_of(&sessions[index], keep))
    }

    /// Whether a call, a card or a note is under way, or an agent was just given a message:
    /// what moves those on is timed, so the loop keeps looking as often as it did.
    pub(crate) fn team_soon(&self, sessions: &[Session]) -> bool {
        let prompted =
            |s: &crate::dock::Session| s.prompted.is_some_and(|at| at.elapsed() < TAKING);
        // News for a parent that's still here to be told it.
        let untold = parents(sessions, &self.gone)
            .into_iter()
            .any(|(member, parent)| {
                let told = self.told.get(&(parent.clone(), member.name.clone()));
                let told = told.copied().unwrap_or(0);
                self.alerts
                    .get(&member.name)
                    .is_some_and(|(count, _)| *count > told)
            });
        // A card waits on a press, which wakes the loop: only a call still waiting on one is
        // timed, as the broker that holds it times it.
        let timed = !self.remote && self.asking.iter().any(|p| !p.late);
        !self.pending.is_empty() || timed || sessions.iter().any(prompted) || untold
    }

    /// Each tab says it needs the person while a card asks them on its behalf, Allow or Deny
    /// another agent's start, which its agent waits on: it turned, and its workspace's chip
    /// said "working", while the card asked (0.11.0's release review, 170).
    pub(crate) fn mark_cards(&mut self, sessions: &mut [Session]) {
        let asking: Vec<String> = (self.asking.iter())
            .filter_map(|p| p.caller.clone())
            .collect();
        for session in sessions.iter_mut() {
            let waits = (session.called()).is_some_and(|name| asking.iter().any(|a| a == name));
            session.card = waits;
        }
    }

    /// Moves every call under way on, and answers those that are done. Returns whether the
    /// screen may have changed.
    pub(crate) fn poll_team(&mut self, sessions: &mut [Session], gone: Vec<Gone>) -> bool {
        if self.remote {
            for gone in gone {
                self.heard.remove(&gone.member.name);
                self.on_turn.remove(&gone.member.name);
                self.gone.insert(gone.member.name.clone(), gone);
            }
            self.mark_orphans(sessions);
            return false;
        }
        for gone in gone {
            let name = gone.member.name.clone();
            self.heard.remove(&name);
            self.on_turn.remove(&name);
            self.was_working.remove(&name);
            *self.stops.entry(name.clone()).or_default() += 1;
            // One that had already ended was said to have when it did.
            if self.was.remove(&name) != Some(Doing::Exited.word()) {
                let read = format!("cellix agent read {name}");
                let text = if gone.exited {
                    format!("{name} exited. Read: {read}")
                } else {
                    format!("{name} was closed. Read: {read}")
                };
                self.alert(&name, text);
            }
            self.gone.insert(name, gone);
        }
        // Each member that stopped working since the last look is news for its parent.
        for index in 0..sessions.len() {
            self.look_at(sessions, index);
        }
        self.end_orphans(sessions);
        self.tell_parents(sessions);
        // A card unanswered while its call waited stays for the person to answer, and the call
        // hears that it does and that the agent will be told; one whose agent has gone goes.
        let mut changed = false;
        let gone = |p: &Pending| {
            p.caller
                .as_deref()
                .is_some_and(|name| member_index(sessions, name).is_none_or(|i| sessions[i].exited))
        };
        let mut kept = VecDeque::new();
        for mut asked in std::mem::take(&mut self.asking) {
            let Step::Consent(start) = &asked.step else {
                continue;
            };
            if gone(&asked) {
                self.effects
                    .push(Effect::Answered(card_key(&start.name, asked.card)));
                changed = true;
                continue;
            }
            if !asked.late && Instant::now() >= asked.until {
                let error = still_asking(start);
                answer(&asked.reply, Answer::fail(code::DENIED, error));
                asked.late = true;
                changed = true;
            }
            kept.push_back(asked);
        }
        self.asking = kept;
        self.mark_cards(sessions);
        if self.pending.is_empty() {
            return changed;
        }
        let mut pending = std::mem::take(&mut self.pending);
        pending.retain_mut(|call| !self.progress(sessions, call));
        // Calls made meanwhile are kept with them.
        pending.append(&mut self.pending);
        self.pending = pending;
        changed
    }

    /// Types `text` into the agent called `name` as a note from Cellix, once the person isn't
    /// typing in it, as a parent hears of its children; nobody waits on it.
    fn tell(&mut self, name: String, text: String) {
        let (reply, _) = std::sync::mpsc::channel();
        self.pending.push(Pending {
            caller: None,
            reply,
            until: Instant::now() + CONSENT_WAIT,
            note: true,
            late: false,
            card: 0,
            step: Step::Message {
                name,
                text: team::note(&text),
                force: false,
                stage: Stage::New,
                then: Then::Reply(Value::Null),
            },
        });
    }

    /// Types what each parent hasn't heard of its children into it, as one note: when it
    /// isn't waiting on them already (the wait tells it), isn't asking the person something
    /// itself, and the person isn't typing in it. A command takes no notes.
    fn tell_parents(&mut self, sessions: &[Session]) {
        let mut news: std::collections::BTreeMap<String, Vec<(String, u64, String)>> =
            std::collections::BTreeMap::new();
        for (member, parent) in parents(sessions, &self.gone) {
            let parent = &parent;
            let Some((count, text)) = self.alerts.get(&member.name) else {
                continue;
            };
            let key = (parent.clone(), member.name.clone());
            if *count > self.told.get(&key).copied().unwrap_or(0) {
                let child = (member.name.clone(), *count, text.clone());
                news.entry(parent.clone()).or_default().push(child);
            }
        }
        for (parent, children) in news {
            let waited = |child: &str| self.pending.iter().any(|p| p.waits_on(&parent, child));
            let (waited, untold): (Vec<_>, Vec<_>) =
                children.into_iter().partition(|(child, ..)| waited(child));
            for (child, count, _) in waited {
                self.told.insert((parent.clone(), child), count);
            }
            let Some(index) = member_index(sessions, &parent) else {
                continue;
            };
            let session = &sessions[index];
            let takes_notes = session.member.as_ref().is_some_and(|m| m.kind != "command");
            if untold.is_empty() || !takes_notes || session.exited {
                for (child, count, _) in untold {
                    self.told.insert((parent.clone(), child), count);
                }
                continue;
            }
            let typing = !session.typed.hold(self.quiet, self.draft).is_zero();
            let noting = self
                .pending
                .iter()
                .any(|p| p.note && p.target() == Some(parent.as_str()));
            if typing || noting || matches!(self.doing(sessions, index), Doing::Asking(_)) {
                continue;
            }
            let notes: Vec<String> = untold.iter().map(|(_, _, t)| team::note(t)).collect();
            for (child, count, _) in untold {
                self.told.insert((parent.clone(), child), count);
            }
            let (reply, _) = std::sync::mpsc::channel();
            self.pending.push(Pending {
                caller: None,
                reply,
                until: Instant::now() + TAKING,
                note: true,
                late: false,
                card: 0,
                step: Step::Message {
                    name: parent,
                    text: notes.join("\n"),
                    force: false,
                    stage: Stage::New,
                    then: Then::Reply(Value::Null),
                },
            });
        }
    }

    /// How the agent that started `sessions[index]` stands, where one did: its own session
    /// here, by what named it as the child started, never another given its name;
    /// else its record as it went, by the same (Codex's 0efc280e review, 3). It's ended only
    /// once seen to end, or once the person's close of it reached it (`Gone::ended`). Not seen
    /// to end, and not running here, it can't be reached: its viewer dropped, its notes
    /// unread, or no host of it here at all, as one whose folder was taken away (#132). That
    /// proves nothing, however long, and the child runs on for the person to stop (#137, A1).
    fn parent_stands(&self, sessions: &[Session], index: usize) -> Option<Stands> {
        let member = sessions[index].member.as_ref()?;
        let parent = member.parent.clone()?;
        // The agent it stands under now (`parent_for`): the live one kept as what its start
        // said, or one resumed from that, or, kept as nothing, by its name.
        let live = parent_for(sessions, member, Some(index));
        // A child started before parents were kept (0.39) is never ended by one: its name
        // finds it a tab to stand under, and only the person's Stop ends it (claude-1's ruling
        // on Codex's 7a1f2d18 review, 4).
        let Some(key) = member.parent_key.as_deref() else {
            return Some(Stands {
                parent,
                here: live,
                ended: false,
                reached: live.is_some(),
            });
        };
        // Else by what it was kept as, across every session and every record of one gone,
        // whatever each is called now; one gone is found by what it was resumed from too.
        let ended_here =
            |i: &usize| *i != index && sessions[*i].exited && sessions[*i].tab_key() == key;
        let here = live.or_else(|| (0..sessions.len()).find(ended_here));
        let gone = self
            .gone
            .values()
            .find(|g| g.key.as_deref() == Some(key) || g.member.formerly.iter().any(|k| k == key));
        let (ended, reached) = match here {
            Some(i) if sessions[i].seen_to_end() => (true, true),
            Some(i) => (false, !sessions[i].exited),
            None if gone.is_some_and(|g| g.ended) => (true, true),
            None => (false, false),
        };
        Some(Stands {
            parent,
            here,
            ended,
            reached,
        })
    }

    /// Ends the children of a parent known to have ended or closed, but those started to
    /// outlive it, which go on as agents of their own. A parent not seen to end, as one whose
    /// host's connection only went, or one never joined as its notes couldn't be read, may
    /// still run: its children run on, its own still, with a tab of their own while it has
    /// none to show them under (9502151b review, 4), each said so on its row (#137, A2).
    fn end_orphans(&mut self, sessions: &mut [Session]) {
        for index in 0..sessions.len() {
            let Some(stands) = self.parent_stands(sessions, index) else {
                continue;
            };
            let parent = stands.parent;
            sessions[index].parent_unreached = !stands.ended && !stands.reached;
            if !stands.ended {
                self.tab_orphan(&mut sessions[index], stands.here.is_none());
                continue;
            }
            let session = &mut sessions[index];
            // On its own now, it has a tab of its own. What it was started by is kept, never
            // changed while it runs, so its starter brought back has it under it again (#199).
            if session.member.as_ref().is_some_and(|m| m.outlive) {
                self.tab_orphan(session, true);
            // Left by an earlier Cellix, it runs on, and that's said (`Session::runs_on`).
            } else if !session.exited && session.stop() {
                let name = session.called().unwrap_or_default().to_string();
                self.say(format!("{name} ended with {parent}, which started it"));
            }
        }
    }

    /// An agent the person closed while it ran, now seen to have ended (`Dock::close`): its
    /// record says so, if it's still the one of that session, and what it started ends with
    /// it at the next look.
    pub(crate) fn ended_after_close(&mut self, name: &str, key: Option<&str>) {
        if let Some(gone) = self.gone.get_mut(name)
            && gone.key.as_deref() == key
        {
            gone.ended = true;
        }
    }

    /// Gives `session` a tab of its own as it's left with no parent to show it under, once:
    /// sent to the background after, it stays there, until a parent has it again (#199).
    fn tab_orphan(&mut self, session: &mut Session, orphan: bool) {
        if !orphan {
            self.orphans.remove(&session.local_id);
        } else if self.orphans.insert(session.local_id) {
            session.tabbed = true;
        }
    }

    /// What a window whose workspace's broker runs the team shows of an agent whose parent
    /// it can't show, by the broker's own rule, ending nothing: a tab of its own, and whether
    /// it's kept for a parent that can't be reached. Before, only the broker's list said so
    /// (Codex's 0efc280e review, 9).
    pub(crate) fn mark_orphans(&mut self, sessions: &mut [Session]) {
        for index in 0..sessions.len() {
            let Some(stands) = self.parent_stands(sessions, index) else {
                continue;
            };
            sessions[index].parent_unreached = !stands.ended && !stands.reached;
            self.tab_orphan(&mut sessions[index], stands.here.is_none());
        }
    }
}

/// How an agent's parent stands (`Team::parent_stands`).
struct Stands {
    parent: String,
    /// Its own session here.
    here: Option<usize>,
    ended: bool,
    /// Running here, so its own end will be seen.
    reached: bool,
}

/// Whether `name` is the parent of an agent running here, though no session here is called
/// it: one whose end isn't proven, as its notes couldn't be read, may still run, and its name
/// stays its own. Another given it was taken for that parent, and its end ended what that
/// parent started (Codex's 68ef337a review, 6).
fn awaited_parent(sessions: &[Session], name: &str) -> bool {
    member_index(sessions, name).is_none()
        && sessions
            .iter()
            .any(|s| !s.exited && s.member.as_ref().and_then(|m| m.parent.as_deref()) == Some(name))
}

/// The running agent that started `member`, as an index into `sessions` (#199). While the
/// session its start was kept by (`Member::parent_key`, the starter's `tab_key`) runs, that
/// session is the parent, whatever it's called or which conversation it holds now. Once it's
/// gone, the parent is the running agent resumed from it, the one resumed first where two
/// were. A member kept by nothing, started before keys were (0.39), goes by its parent's
/// name, and only to an agent that started before it did, so one that took a gone agent's
/// name doesn't take its helpers. `own` is the member's own session, where it has one here.
pub(crate) fn parent_for(
    sessions: &[Session],
    member: &crate::hold::Member,
    own: Option<usize>,
) -> Option<usize> {
    let live = |i: &usize| Some(*i) != own && !sessions[*i].exited;
    if let Some(job) = &member.parent_key {
        return kept_by(sessions, job, own);
    }
    let name = member.parent.as_deref()?;
    let parent = (0..sessions.len())
        .filter(live)
        .find(|i| sessions[*i].called() == Some(name))?;
    match own {
        Some(own) => started_before(&sessions[parent], &sessions[own]).then_some(parent),
        None => Some(parent),
    }
}

/// The running agent whose session is `job`, by its `Session::tab_key`, but `own`: while that
/// session runs, it; once it's gone, the running agent resumed from it, the one resumed first
/// where two were. Never by a name.
fn kept_by(sessions: &[Session], job: &str, own: Option<usize>) -> Option<usize> {
    let live = |i: &usize| Some(*i) != own && !sessions[*i].exited;
    let running = (0..sessions.len())
        .filter(live)
        .find(|i| sessions[*i].tab_key() == job);
    if running.is_some() {
        return running;
    }
    let resumed = |i: &usize| {
        (sessions[*i].member.as_ref()).is_some_and(|m| m.formerly.iter().any(|j| j == job))
    };
    let mut from = (0..sessions.len()).filter(live).filter(resumed);
    let first = from.next()?;
    Some(from.fold(first, |a, b| {
        if started_before(&sessions[b], &sessions[a]) {
            b
        } else {
            a
        }
    }))
}

/// The running agent that started the session at `index` (`parent_for`).
pub(crate) fn parent_index(sessions: &[Session], index: usize) -> Option<usize> {
    parent_for(sessions, sessions[index].member.as_ref()?, Some(index))
}

/// The agent the session at `index` stands under where the lists show it: the running one the
/// person put it under ("Put Under", `Member::under`), else the one that started it
/// (`parent_index`). For showing only: who it ends with, who is told of it and who may wait on
/// it go by `parent_index`, and an agent can't set it (to-do #250).
pub(crate) fn shown_under(sessions: &[Session], index: usize) -> Option<usize> {
    chosen_under(sessions, index).or_else(|| parent_index(sessions, index))
}

/// The running agent the person put the session at `index` under, while that one runs and
/// doesn't itself stand under it.
pub(crate) fn chosen_under(sessions: &[Session], index: usize) -> Option<usize> {
    let chosen = (sessions[index].member.as_ref()).and_then(|m| m.under.as_deref())?;
    kept_by(sessions, chosen, Some(index)).filter(|lead| !reaches(sessions, *lead, index))
}

/// Whether the session at `from` stands under `top` where it's shown, at any depth: what keeps
/// a choice from putting an agent under one of its own.
pub(crate) fn reaches(sessions: &[Session], from: usize, top: usize) -> bool {
    let mut at = Some(from);
    for _ in 0..=sessions.len() {
        let Some(i) = at else {
            return false;
        };
        if i == top {
            return true;
        }
        let chosen = (sessions[i].member.as_ref()).and_then(|m| m.under.as_deref());
        at = chosen
            .and_then(|key| kept_by(sessions, key, Some(i)))
            .or_else(|| parent_index(sessions, i));
    }
    // A loop the records make, as starters that started each other: treated as reaching.
    true
}

/// The lead at the top of the family the session at `index` is shown in: itself, where it
/// stands under none.
pub(crate) fn top_lead(sessions: &[Session], index: usize) -> usize {
    let mut top = index;
    for _ in 0..sessions.len() {
        match shown_under(sessions, top) {
            Some(over) if over != index => top = over,
            _ => break,
        }
    }
    top
}

/// The slot of the colour of the lead the session at `index` stands under, for its tab: none
/// where it stands under none.
pub(crate) fn lead_over(sessions: &[Session], index: usize) -> Option<u8> {
    shown_under(sessions, index)?;
    let top = sessions.get(top_lead(sessions, index))?;
    top.member.as_ref()?.lead.colour
}

/// How many colours leads have. A third lead takes the first's again: the line its helpers
/// hang from and their tips say whose they are (claude-1's ruling, #250).
pub(crate) const LEAD_COLOURS: u8 = 2;

/// Gives each lead shown with helpers a colour of its own, the least used among the leads
/// here, where it has none yet. Once given it's kept, so others that come and go don't move
/// it, nor does a restart. True when one was given.
pub(crate) fn colour_leads(sessions: &mut [Session]) -> bool {
    let mut tops: Vec<usize> = (0..sessions.len())
        .filter(|i| !sessions[*i].exited && shown_under(sessions, *i).is_some())
        .map(|i| top_lead(sessions, i))
        .collect();
    tops.sort_unstable();
    tops.dedup();
    let colour = |s: &Session| s.member.as_ref().and_then(|m| m.lead.colour);
    let mut changed = false;
    for &top in &tops {
        if colour(&sessions[top]).is_some() || sessions[top].member.is_none() {
            continue;
        }
        let used = |c: u8| {
            (tops.iter())
                .filter(|i| colour(&sessions[**i]).map(|k| k % LEAD_COLOURS) == Some(c))
                .count()
        };
        let pick = (0..LEAD_COLOURS).min_by_key(|c| used(*c)).unwrap_or(0);
        changed |= set_lead(&mut sessions[top], |look| look.colour = Some(pick)).is_ok();
    }
    changed
}

/// Changes how `session` is shown as a lead, here and beside its host.
pub(crate) fn set_lead(
    session: &mut Session,
    change: impl FnOnce(&mut crate::hold::LeadLook),
) -> std::io::Result<()> {
    let Some(mut look) = session.member.as_ref().map(|m| m.lead) else {
        return Ok(());
    };
    change(&mut look);
    if let Some(socket) = session.socket() {
        crate::hold::set_lead(socket, look)?;
    }
    if let Some(member) = &mut session.member {
        member.lead = look;
    }
    Ok(())
}

/// The name of the agent that started the session at `index`, where that one has ended here and
/// the person hasn't put it under another: what it stands with others under, as "Started by
/// claude-2, ended" (to-do #250).
pub(crate) fn ended_lead(sessions: &[Session], index: usize) -> Option<&str> {
    let session = &sessions[index];
    let member = session.member.as_ref()?;
    let parent = member.parent.as_deref()?;
    let shown = shown_under(sessions, index);
    (!session.exited && shown.is_none()).then_some(parent)
}

/// The others started by the same ended agent as the one at `index` (`ended_lead`), by the
/// same start's key where the records keep one: what one press puts under an agent together.
pub(crate) fn ended_lead_helpers(sessions: &[Session], index: usize) -> Vec<usize> {
    let Some(parent) = ended_lead(sessions, index) else {
        return Vec::new();
    };
    let key = |i: usize| (sessions[i].member.as_ref()).and_then(|m| m.parent_key.as_deref());
    (0..sessions.len())
        .filter(|i| ended_lead(sessions, *i) == Some(parent) && key(*i) == key(index))
        .collect()
}

/// Whether `a` started before `b`: by when their hosts began, where both are held, as that
/// outlasts a restart; else by when each started or was joined here.
fn started_before(a: &Session, b: &Session) -> bool {
    let began = |s: &Session| {
        let notes = s.socket()?.with_extension("json");
        std::fs::symlink_metadata(notes).ok()?.created().ok()
    };
    match (began(a), began(b)) {
        (Some(a), Some(b)) => a < b,
        _ => a.born < b.born,
    }
}

/// Each member here and each that has ended, with the running agent it stands under, by
/// that agent's name now: who is told of it (`parent_for`).
fn parents<'a>(
    sessions: &'a [Session],
    gone: &'a HashMap<String, Gone>,
) -> Vec<(&'a crate::hold::Member, String)> {
    let here = sessions.iter().enumerate();
    let here = here.filter_map(|(i, s)| Some((s.member.as_ref()?, Some(i))));
    let ended = gone.values().map(|g| (&g.member, None));
    here.chain(ended)
        .filter_map(|(member, own)| {
            let parent = parent_for(sessions, member, own)?;
            Some((member, sessions[parent].called()?.to_string()))
        })
        .collect()
}

/// Refuses a message that's empty, or blank once what can't be typed is out of it: nothing of
/// it would go in, and its Enter would send what the person has begun.
fn refuse_blank(text: &str) -> Option<Answer> {
    let error = "there's nothing in that message to type: it's blank, or control characters alone";
    let blank = crate::dock::pasteable(text).trim().is_empty();
    blank.then(|| Answer::fail(code::USAGE, error))
}

/// The session other agents call `name`: the running one, where one that has ended goes by
/// it too (#199).
pub(crate) fn member_index(sessions: &[Session], name: &str) -> Option<usize> {
    let mut named = sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.called() == Some(name));
    let mut all = named.clone();
    (named.find(|(_, s)| !s.exited).or_else(|| all.next())).map(|(i, _)| i)
}

/// The session a call came from, by where it's held or else by its name.
pub(crate) fn caller_index(sessions: &[Session], from: &Caller) -> Option<usize> {
    let held = from.held.as_deref().and_then(|held| {
        let mut sessions = sessions.iter();
        sessions.position(|s| s.socket().is_some_and(|socket| socket == Path::new(held)))
    });
    held.or_else(|| from.name.as_deref().and_then(|n| member_index(sessions, n)))
}

/// Takes a member started as a command for the agent its own hooks say it is: a wrapper
/// such as `claude-ds`, a script that runs Claude Code on another model, is Claude Code to
/// the agents it works with, so what they send it says who sent it.
fn learn_kind(sessions: &mut [Session], index: usize, agent: &str) {
    let Some(kind) = crate::agents::program_of(crate::agents::tab_name(agent)) else {
        return;
    };
    if let Some(member) = sessions[index].member.as_mut()
        && member.kind == "command"
    {
        member.kind = kind.to_string();
    }
}

/// The text of a message as it arrives: from an agent to an agent, marked with who sent it.
fn as_sent(sessions: &[Session], caller: &Option<String>, to: usize, text: &str) -> String {
    let to_agent = sessions[to]
        .member
        .as_ref()
        .is_some_and(|m| m.kind != "command");
    match caller {
        Some(sender) if to_agent => team::tagged(sender, text),
        _ => text.to_string(),
    }
}

/// What the card calls the folder a start runs in: None for this one.
fn place_of(root: &Path, folder: &Path) -> Option<String> {
    let here = dunce::canonicalize(root).is_ok_and(|root| root == folder);
    (!here && folder != root).then(|| {
        let relative = folder.strip_prefix(root).unwrap_or(folder);
        let relative = relative.to_string_lossy().into_owned();
        if cfg!(windows) {
            relative.replace('\\', "/")
        } else {
            relative
        }
    })
}
