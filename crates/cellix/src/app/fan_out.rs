//! An approved plan's steps given out to the harness's roles at once: the app's side of
//! `crate::fanout`. Approving a plan whose steps say which wait on which, with a harness
//! approved and its roles open in tabs, types each step that waits on nothing into a free role
//! suited to it, together, and each that waits as what it waits on is done: a step is done
//! when the role that holds it ends a turn it began after the step went in. The agent that
//! sent the plan is told what went where, so it doesn't do those steps too; the lead hears as
//! each finishes and what started next; the person reads it in the bar and on Manage harness.
//!
//! A step goes to one role at a time: it leaves Waiting only to be sent, a role holds one step
//! at once, and a role that closes gives its step back to Waiting for the next free one.
//! Nothing is kept past the window: a step out when Cellix quits stays with its role.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use cellix_agent::team::{self, Answer, Asked, Call, Caller, code};

use super::*;
use crate::fanout::{self, Mode, Role, Run, State};
use crate::team_core::Doing;

/// How long a role that didn't take a step rests before it's given another.
const REST: Duration = Duration::from_secs(30);
/// How long a step's words wait while the person types in the role's tab.
const SEND_WAIT: u64 = 600;
/// How often the harness's pause is read again while steps wait.
const FACTS_LOOK: Duration = Duration::from_secs(2);

/// What the harness says of itself and its roles, as `fan_out_facts` last read it.
#[derive(Clone, Debug, Default)]
struct Facts {
    approved: bool,
    paused: bool,
    lead_stem: Option<String>,
    /// Each tab Team opened's role: its file's name, its title and its stages.
    roles: Vec<(String, String, Vec<String>)>,
}

/// A plan given out, by an id of its own, and what the person read as its steps started.
pub(crate) struct Out {
    id: u64,
    pub(crate) run: Run,
    /// "Steps 1 and 3 started together: …", the last time more than one did.
    pub(crate) together: String,
    /// The agent that sent the plan, where its hooks said: it holds none of its steps.
    author: Option<String>,
}

/// Approved plans' steps given out, and the choice for the plan waiting.
#[derive(Default)]
pub(crate) struct Fanout {
    pub(crate) runs: Vec<Out>,
    next_id: u64,
    /// The plan bar's choice for the plan waiting: subagents unless the person picks a team.
    pub(crate) mode: Mode,
    /// The plan waiting's steps, where a harness is approved and they say what waits on what,
    /// and the harness lead's role, which takes none of them.
    pub(crate) preview: Option<(Vec<fanout::Step>, Option<String>)>,
    /// Steps' words on their way into roles' tabs: the run, the step and the answer to come.
    sending: Vec<(u64, usize, Receiver<String>)>,
    /// Roles that didn't take a step lately, and until when they rest.
    resting: HashMap<String, Instant>,
    /// What the harness and its roles were, when that was read, and how many tabs Team had
    /// opened then.
    facts: Option<(Facts, Instant, usize)>,
}

impl Fanout {
    /// The plan was answered: the next one starts from the default.
    pub(crate) fn plan_closed(&mut self) {
        self.mode = Mode::default();
        self.preview = None;
    }

    /// The run in front: the newest still going, else the newest.
    pub(crate) fn shown(&self) -> Option<&Out> {
        (self.runs.iter().rev())
            .find(|o| o.run.going())
            .or_else(|| self.runs.last())
    }
}

impl App {
    /// Reads the plan waiting for steps that would go out apart, for the plan bar to offer how
    /// their roles work together.
    pub(super) fn preview_fan_out(&mut self, path: &Path) {
        self.fanout.preview = None;
        #[cfg(unix)]
        {
            let Some(summary) = crate::harness_revisions::summary(self.workspace.root()) else {
                return;
            };
            let text = std::fs::read_to_string(path).unwrap_or_default();
            let steps = fanout::parse(&text);
            if !steps.is_empty() {
                self.fanout.preview = Some((steps, summary.lead_stem));
            }
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    /// The steps that start at once on approving the plan waiting, by number, and whether a
    /// role is open to take them: for the plan bar, drawn often, so from what's at hand.
    pub(super) fn fan_out_preview(&self) -> Option<(Vec<u32>, bool)> {
        let (steps, lead_stem) = self.fanout.preview.as_ref()?;
        let first: Vec<u32> = (steps.iter())
            .filter(|s| s.after.is_empty())
            .map(|s| s.number)
            .collect();
        let open = (self.agents.team_tabs.iter()).any(|(stem, serial, _)| {
            Some(stem) != lead_stem.as_ref()
                && self.dock.sessions.iter().any(|s| {
                    s.serial() == *serial
                        && !s.exited
                        && s.called().is_some_and(|n| !n.starts_with("harness-lead-"))
                })
        });
        Some((first, open))
    }

    /// The lead's session, by the name others reach it by: the broker's `harness-lead-` tab,
    /// else one opened from the lead's role.
    fn fan_out_lead(&self, lead_stem: Option<&str>) -> Option<String> {
        let live = |s: &&crate::dock::Session| !s.exited && s.member.is_some();
        let broker = (self.dock.sessions.iter().filter(live))
            .find(|s| s.called().is_some_and(|n| n.starts_with("harness-lead-")));
        let from_role = || {
            let (_, serial, _) = (self.agents.team_tabs.iter()).find(|(stem, serial, _)| {
                Some(stem.as_str()) == lead_stem
                    && self
                        .dock
                        .sessions
                        .iter()
                        .filter(live)
                        .any(|s| s.serial() == *serial)
            })?;
            self.dock.sessions.iter().find(|s| s.serial() == *serial)
        };
        broker
            .or_else(from_role)
            .and_then(|s| s.called().map(str::to_string))
    }

    /// What the harness says of itself and its roles, read again every two seconds or as Team
    /// opens a tab: reading it takes the harness's record and the roles' files, and steps
    /// waiting for a free role look on every poll.
    fn fan_out_facts(&mut self) -> Facts {
        let tabs = self.agents.team_tabs.len();
        if let Some((facts, at, seen)) = &self.fanout.facts
            && at.elapsed() < FACTS_LOOK
            && *seen == tabs
        {
            return facts.clone();
        }
        let root = self.workspace.root();
        let home = if cfg!(test) {
            None
        } else {
            crate::settings::home()
        };
        let found = crate::roles::find(root, home.as_deref());
        // Whether one is approved, whether it's paused, its lead's role, and each stage's role.
        #[cfg(unix)]
        let (approved, paused, lead_stem, stages) = {
            let stages: Vec<(String, String)> = crate::harness_revisions::History::read(root)
                .ok()
                .and_then(|h| {
                    let id = h.head()?.to_string();
                    let workflow = h.revision(&id).ok()?.proposal.strategy.workflow.clone()?;
                    Some(
                        (workflow.stages.iter())
                            .map(|s| (s.role.clone(), s.id.clone()))
                            .collect(),
                    )
                })
                .unwrap_or_default();
            let summary = crate::harness_revisions::summary(root);
            (
                summary.is_some(),
                summary.as_ref().is_none_or(|s| s.paused),
                summary.and_then(|s| s.lead_stem),
                stages,
            )
        };
        #[cfg(not(unix))]
        let (approved, paused, lead_stem, stages): (
            bool,
            bool,
            Option<String>,
            Vec<(String, String)>,
        ) = (false, true, None, Vec::new());
        let roles = (self.agents.team_tabs.iter())
            .map(|(stem, _, _)| {
                let title = (found.iter())
                    .find(|r| r.stem == *stem)
                    .map_or_else(|| crate::roles::title(stem), |r| r.name.clone());
                let does: Vec<String> = (stages.iter())
                    .filter(|(role, _)| role == stem)
                    .map(|(_, stage)| stage.clone())
                    .collect();
                (stem.clone(), title, does)
            })
            .collect();
        let facts = Facts {
            approved,
            paused,
            lead_stem,
            roles,
        };
        self.fanout.facts = Some((facts.clone(), Instant::now(), tabs));
        facts
    }

    /// The harness's roles open in tabs here, but for the lead, which gives the work out: each
    /// as Team opened it, with its title and what it does.
    fn roles_open(&self, facts: &Facts) -> Vec<(Role, usize)> {
        let lead_stem = facts.lead_stem.as_deref();
        let mut open = Vec::new();
        for (stem, serial, _) in &self.agents.team_tabs {
            if Some(stem.as_str()) == lead_stem {
                continue;
            }
            let Some(index) = (self.dock.sessions.iter())
                .position(|s| s.serial() == *serial && !s.exited && s.member.is_some())
            else {
                continue;
            };
            let Some(name) = self.dock.sessions[index].called() else {
                continue;
            };
            if name.starts_with("harness-lead-") {
                continue;
            }
            let Some((_, title, does)) = facts.roles.iter().find(|(s, _, _)| s == stem) else {
                continue;
            };
            if open.iter().any(|(r, _): &(Role, usize)| r.name == name) {
                continue;
            }
            open.push((Role::new(name, title, does), index));
        }
        open
    }

    /// Gives an approved plan's steps out, where it says which wait on which, a harness is
    /// approved and a role is open to take them. Gives what the agent that sent the plan is
    /// told: what went where, and not to do those steps itself.
    pub(super) fn fan_out_plan(
        &mut self,
        path: &Path,
        decision: &Decision,
        kept: Option<&Path>,
    ) -> Option<String> {
        {
            let text = match decision.edited() {
                Some(text) => text.to_string(),
                None => std::fs::read_to_string(path).ok()?,
            };
            let steps = fanout::parse(&text);
            if steps.is_empty() {
                return None;
            }
            // Read afresh: the harness may have been paused, or a role opened, while it waited.
            self.fanout.facts = None;
            let facts = self.fan_out_facts();
            if !facts.approved {
                return None;
            }
            // The agent waiting on it through its hooks, which a step isn't given to.
            let author = (self.agents.running.iter().rev())
                .find(|a| a.detail == cellix_agent::hook::PLAN_WAITING && !a.name.is_empty())
                .map(|a| a.name.clone());
            let open = self.roles_open(&facts);
            if open.iter().all(|(r, _)| Some(&r.name) == author.as_ref()) {
                self.say(
                    "No role is open to take the plan's steps, so they weren't given out. Open roles in Manage harness's Team",
                );
                return None;
            }
            let plan = kept.map_or_else(|| path.display().to_string(), |k| self.relative(k));
            let mode = self.fanout.mode;
            // Runs that are over make way: the newest stays to be read on Manage harness.
            self.fanout.runs.retain(|o| o.run.going());
            let id = self.fanout.next_id;
            self.fanout.next_id += 1;
            self.fanout.runs.push(Out {
                id,
                run: Run::new(plan, mode, steps),
                together: String::new(),
                author: author.clone(),
            });
            let paused = facts.paused;
            let started = if paused {
                Vec::new()
            } else {
                self.give_steps(id)
            };
            let out = self.fanout.runs.iter().find(|o| o.id == id)?;
            let mode_words = match mode {
                Mode::Subagents => "run as subagents, each reporting only to the lead",
                Mode::Team => "run as a team, whose roles message each other",
            };
            let mut handed = format!(
                "Cellix is giving this plan's steps to the harness's roles, {mode_words}: {}.",
                out.run.status_by_name()
            );
            if started.len() > 1 {
                handed.push(' ');
                handed.push_str(&fanout::together(&started));
            }
            if paused {
                handed.push_str(" The harness is paused: they go out once the person resumes it.");
            }
            handed.push_str(
                " Each step that waits goes out as what it waits on is done. The steps given out \
                 are under way in other sessions, so doing one yourself would do it twice; you're \
                 told as each one finishes, and `cellix agent read NAME` reads a role's report.",
            );
            let said = if started.len() > 1 {
                fanout::together(&started)
            } else if started.is_empty() {
                "The plan's steps wait for a free role.".to_string()
            } else {
                format!(
                    "Step {} started in {}.",
                    started[0],
                    out.run.tab_of(started[0])
                )
            };
            self.say(said);
            // Through a hook, the answer can't carry this: it's typed into the agent's tab.
            if let Some(author) = author {
                self.fan_out_tell(&author, handed.clone());
            }
            Some(handed)
        }
    }

    /// Gives run `id`'s steps that can go out now to the free roles suited to them. Gives the
    /// numbers of those it sent.
    fn give_steps(&mut self, id: u64) -> Vec<u32> {
        let Some(at) = self.fanout.runs.iter().position(|o| o.id == id) else {
            return Vec::new();
        };
        if self.fanout.runs[at].run.ready().is_empty() {
            return Vec::new();
        }
        let facts = self.fan_out_facts();
        let lead_stem = facts.lead_stem.clone();
        let open = self.roles_open(&facts);
        let held: Vec<String> = (self.fanout.runs.iter())
            .flat_map(|o| o.run.holders().into_iter().map(|(_, r)| r.name.clone()))
            .collect();
        let now = Instant::now();
        self.fanout.resting.retain(|_, until| *until > now);
        let author = self.fanout.runs[at].author.clone();
        let free: Vec<Role> = (open.iter())
            .filter(|(role, index)| {
                !held.contains(&role.name)
                    && Some(&role.name) != author.as_ref()
                    && !self.fanout.resting.contains_key(&role.name)
                    && matches!(self.doing(*index), Doing::Done(_) | Doing::Failed(_))
            })
            .map(|(role, _)| role.clone())
            .collect();
        let open: Vec<Role> = open.into_iter().map(|(r, _)| r).collect();
        let picked = self.fanout.runs[at].run.pick(&open, &free);
        if picked.is_empty() {
            return Vec::new();
        }
        let lead = self.fan_out_lead(lead_stem.as_deref());
        let mut started = Vec::new();
        for (step, f) in &picked {
            self.fanout.runs[at].run.states[*step] = State::Sending(free[*f].clone());
        }
        for (step, f) in picked {
            let role = free[f].clone();
            let run = &self.fanout.runs[at].run;
            let text = run.brief(step, lead.as_deref());
            started.push(run.steps[step].number);
            let heard = self.fan_out_send(&role.name, text);
            self.fanout.sending.push((id, step, heard));
        }
        if started.len() > 1 {
            self.fanout.runs[at].together = fanout::together(&started);
        }
        started
    }

    /// Types `text` into the session called `name`, as a note from Cellix, as `cellix agent
    /// send` would: the answer comes once it's in.
    fn fan_out_send(&mut self, name: &str, text: String) -> Receiver<String> {
        let (reply, heard) = std::sync::mpsc::channel();
        let asked = Asked {
            from: Caller::default(),
            call: Call::Send {
                name: name.to_string(),
                text: team::note(&text),
                wait: false,
                force: false,
                timeout: SEND_WAIT,
            },
        };
        self.agent_call(asked, reply);
        heard
    }

    /// Tells the session called `name` something, with nothing waiting on the answer.
    fn fan_out_tell(&mut self, name: &str, text: String) {
        let _ = self.fan_out_send(name, text);
    }

    /// Follows the steps given out: those taken, those done, a role that closed or didn't take
    /// one, and the steps that can go out now. The lead hears what changed, and the person
    /// reads it in the bar and on Manage harness. True when anything did.
    pub(super) fn poll_fan_out(&mut self) -> bool {
        let mut changed = self.refresh_plan_steps();
        if self.fanout.runs.iter().all(|o| !o.run.going()) {
            return changed;
        }
        // (run, what the lead hears, what the person reads)
        let mut news: Vec<(u64, String, String)> = Vec::new();
        // The answers to steps typed in.
        let mut i = 0;
        while i < self.fanout.sending.len() {
            let (id, step, heard) = &self.fanout.sending[i];
            let (id, step) = (*id, *step);
            let answer = match heard.try_recv() {
                Ok(line) => serde_json::from_str::<Answer>(&line)
                    .unwrap_or_else(|_| Answer::fail(code::FAILED, "its answer couldn't be read")),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Answer::fail(code::FAILED, "Cellix stopped sending it")
                }
            };
            self.fanout.sending.remove(i);
            changed = true;
            let Some(out) = self.fanout.runs.iter_mut().find(|o| o.id == id) else {
                continue;
            };
            let State::Sending(role) = out.run.states[step].clone() else {
                continue;
            };
            let number = out.run.steps[step].number;
            if answer.code == code::OK {
                let turns = self.team.turns.get(&role.name).copied().unwrap_or(0);
                out.run.states[step] = State::Held { role, turns };
            } else {
                // Back to wait for the next free role; this one rests a while.
                out.run.states[step] = State::Waiting;
                self.fanout
                    .resting
                    .insert(role.name.clone(), Instant::now() + REST);
                let why = answer.error.trim_end_matches('.').to_string();
                news.push((
                    id,
                    format!(
                        "{} didn't take step {number} ({why}); it goes to the next free role.",
                        role.name
                    ),
                    format!(
                        "Step {number} didn't reach {} ({why}): it goes to the next free role.",
                        role.tab()
                    ),
                ));
            }
        }
        // The steps held: done once their role ends a turn begun after it went in.
        let mut ended: Vec<(u64, usize, State)> = Vec::new();
        for out in &self.fanout.runs {
            for (step, state) in out.run.states.iter().enumerate() {
                let State::Held { role, turns } = state else {
                    continue;
                };
                let number = out.run.steps[step].number;
                let index = self.member_index(&role.name);
                let gone = index.is_none_or(|i| self.dock.sessions[i].exited);
                if gone {
                    ended.push((out.id, step, State::Waiting));
                    news.push((
                        out.id,
                        format!(
                            "{} closed while it held step {number}; it goes to the next free role.",
                            role.name
                        ),
                        format!(
                            "{} closed: step {number} goes to the next free role.",
                            crate::setup_page::sentence(&role.tab())
                        ),
                    ));
                    continue;
                }
                let now = self.team.turns.get(&role.name).copied().unwrap_or(0);
                if now <= *turns {
                    continue;
                }
                match index.map(|i| self.doing(i)) {
                    Some(Doing::Done(_)) => {
                        ended.push((out.id, step, State::Done(role.clone())));
                        news.push((
                            out.id,
                            format!(
                                "Step {number} is done: {} ({}) finished its turn. Read its report with `cellix agent read {}`.",
                                role.name, role.title, role.name
                            ),
                            format!("Step {number} is done in {}.", role.tab()),
                        ));
                    }
                    Some(Doing::Failed(_)) => {
                        ended.push((out.id, step, State::Stopped(role.clone())));
                        news.push((
                            out.id,
                            format!(
                                "Step {number} stopped: {} ({}) ended its turn on an error. The steps that wait on it stay waiting: tell it what to do, or do the step yourself.",
                                role.name, role.title
                            ),
                            format!("Step {number} stopped on an error in {}.", role.tab()),
                        ));
                    }
                    _ => {}
                }
            }
        }
        for (id, step, state) in ended {
            if let Some(out) = self.fanout.runs.iter_mut().find(|o| o.id == id) {
                out.run.states[step] = state;
                changed = true;
            }
        }
        // What can go out now, while the harness isn't paused: a role that was busy may be free
        // by now, which its hooks' word says without passing this way.
        let waiting = (self.fanout.runs.iter()).any(|o| !o.run.ready().is_empty());
        if waiting && !self.fan_out_facts().paused {
            let ids: Vec<u64> = self.fanout.runs.iter().map(|o| o.id).collect();
            for id in ids {
                let started = self.give_steps(id);
                if started.is_empty() {
                    continue;
                }
                changed = true;
                let Some(out) = self.fanout.runs.iter().find(|o| o.id == id) else {
                    continue;
                };
                let said = if started.len() > 1 {
                    fanout::together(&started)
                } else {
                    format!(
                        "Step {} started in {}.",
                        started[0],
                        out.run.tab_of(started[0])
                    )
                };
                let whom: Vec<String> = (started.iter())
                    .map(|n| format!("step {n} to {}", out.run.name_of(*n)))
                    .collect();
                news.push((id, format!("Gave {}.", whom.join(" and ")), said));
                // A team hears who joined, to message them where their work meets.
                if out.run.mode == Mode::Team {
                    let joined: Vec<(u32, Role)> = (out.run.holders().into_iter())
                        .filter(|(n, _)| started.contains(n))
                        .map(|(n, r)| (n, r.clone()))
                        .collect();
                    let already: Vec<String> = (out.run.holders().into_iter())
                        .filter(|(n, _)| !started.contains(n))
                        .map(|(_, r)| r.name.clone())
                        .collect();
                    for name in already {
                        let words: Vec<String> = (joined.iter())
                            .map(|(n, r)| format!("step {n} started with {} ({})", r.name, r.title))
                            .collect();
                        let text = format!(
                            "From the plan you're on, as a team: {}. Message them with `cellix agent send NAME \"…\"` where your work meets theirs.",
                            words.join(", ")
                        );
                        self.fan_out_tell(&name, text);
                    }
                }
            }
        }
        if news.is_empty() {
            return changed;
        }
        // The lead hears it all in one note per plan, with where things stand.
        let lead_stem = self.fan_out_facts().lead_stem;
        let lead = self.fan_out_lead(lead_stem.as_deref());
        let ids: Vec<u64> = news.iter().map(|(id, _, _)| *id).collect();
        let mut said = Vec::new();
        for id in ids
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
        {
            let Some(out) = self.fanout.runs.iter().find(|o| o.id == id) else {
                continue;
            };
            let heard: Vec<&str> = (news.iter())
                .filter(|(n, _, _)| *n == id)
                .map(|(_, lead, _)| lead.as_str())
                .collect();
            said.extend(
                (news.iter())
                    .filter(|(n, _, _)| *n == id)
                    .map(|(_, _, person)| person.clone()),
            );
            let (finished, count) = (out.run.finished(), out.run.steps.len());
            let now = if finished {
                format!(
                    "All {count} steps of the plan are done. Check the finished work against the plan's criteria once."
                )
            } else {
                format!("Now: {}.", out.run.status_by_name())
            };
            let text = format!("Plan steps: {} {now}", heard.join(" "));
            if finished {
                said.push(format!("All {count} steps of the plan are done."));
            }
            if let Some(lead) = &lead {
                self.fan_out_tell(lead, text);
            }
        }
        self.say(said.join(" "));
        true
    }

    /// Refresh the Manage page in front. Polling the workers themselves is
    /// workspace-wide and must still happen only once per turn.
    pub(super) fn refresh_plan_steps(&mut self) -> bool {
        if self.setup_page.is_none() {
            return false;
        }
        let shown = self.fan_out_line();
        if let Some(page) = &mut self.setup_page
            && page.plan != shown
        {
            page.plan = shown;
            return true;
        }
        false
    }

    /// What Manage harness says of the plan in front: where each step is, and what started
    /// together and how the roles work.
    fn fan_out_line(&self) -> Option<crate::setup_page::PlanShown> {
        let out = self.fanout.shown()?;
        let run = &out.run;
        let how = match run.mode {
            Mode::Subagents => "Run as subagents: each role reports only to the lead.",
            Mode::Team => "Run as a team: the roles message each other directly.",
        };
        let caption = if out.together.is_empty() {
            how.to_string()
        } else {
            format!("{} {how}", out.together)
        };
        Some(crate::setup_page::PlanShown {
            lines: run.lines(),
            caption,
            out: run.out(),
        })
    }
}
