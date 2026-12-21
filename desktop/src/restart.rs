//! Restart Workspace Server, from Desktop (#116): `cellix server restart` on the workspace's
//! machine, run over Desktop's own connection there, so it works while the server is hung and
//! its own palette can't answer. The workspace follows the new server by itself. A server that
//! doesn't answer is ended only once the person says so, as that loses what it hadn't saved,
//! and only while it's still the server they were asked about (batch 5 review, B).
use crate::servers::{self, Ran};
use crate::terminal::Restart;
use crate::{Bookmark, Desktop, Kind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// How long a workspace whose server was ended by force is watched to open its folder again.
const FOLLOW: Duration = Duration::from_secs(60);

/// A restart running on a workspace's machine.
pub(crate) struct Restarting {
    entry: Bookmark,
    /// The runtime the workspace had as it was asked: what a forced end ended.
    runtime: Option<String>,
    done: Receiver<Result<Ran, String>>,
}

/// A workspace whose server was ended by force: it said no goodbye, so the workspace asks
/// again for the runtime it had, and is refused, or finds its session ended. Once it stops
/// there, on that runtime, it joins the folder's new server instead; once it's connected to
/// another, there's nothing more to follow.
pub(crate) struct Following {
    entry: Bookmark,
    pub(crate) runtime: String,
    until: Instant,
}

/// A restart that found the workspace's server not answering, waiting on the person: one for
/// each such restart, each answered by its own controls.
#[derive(Clone, Debug)]
pub(crate) struct Hung {
    /// Which question this is, as the dialog and the answer name it.
    pub id: u64,
    pub entry: Bookmark,
    /// What ending it loses and what keeps running, as the machine's Cellix said it.
    pub ends: String,
    /// The hung server, as the machine's Cellix named it: ended only while it's still that one
    /// (`cellix server restart --force --expect=ID`).
    pub expect: String,
}

static ASKED: AtomicU64 = AtomicU64::new(1);

impl Hung {
    pub(crate) fn new(entry: Bookmark, ends: String, expect: String) -> Self {
        Self {
            id: ASKED.fetch_add(1, Ordering::Relaxed),
            entry,
            ends,
            expect,
        }
    }
}

/// What a forced end's follow does next, for the workspace as it is now.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Waits: the workspace hasn't been refused yet.
    Keep,
    /// Refused on the runtime that was ended: it joins the folder's new server.
    Join,
    /// Nothing more to follow: connected to another runtime, or out of time.
    Retire,
}

/// The follow's next step: only for the runtime that was ended, and done once the workspace
/// is on another.
pub(crate) fn follow_step(
    runtime: &str,
    identity: Option<&str>,
    blocked: bool,
    expired: bool,
) -> Step {
    if identity != Some(runtime) {
        Step::Retire
    } else if blocked {
        Step::Join
    } else if expired {
        Step::Retire
    } else {
        Step::Keep
    }
}

impl Desktop {
    /// Whether workspace `i` has a server Desktop can restart: a Cellix workspace, not a
    /// terminal of its own.
    pub(crate) fn can_restart_server(&self, i: usize) -> bool {
        self.tabs.get(i).is_some_and(|t| {
            !crate::standalone(&t.entry) && servers::command(&t.entry, &["restart"], None).is_some()
        })
    }

    /// Restarts workspace `i`'s server on its machine; `expect` ends one that doesn't answer
    /// while it's still the one the machine's Cellix named so.
    pub(crate) fn restart_workspace_server(&mut self, i: usize, expect: Option<String>) {
        if !self.can_restart_server(i) {
            return;
        }
        let tab = &mut self.tabs[i];
        let entry = tab.entry.clone();
        if self.restarting.iter().any(|r| r.entry.same_target(&entry)) {
            return;
        }
        tab.client.restart = Some(Restart::Running);
        let runtime = tab.client.identity().map(str::to_owned);
        let expecting = expect.map(|id| format!("--expect={id}"));
        let mut args = vec!["restart"];
        // The offer's starts Desktop's own Cellix as the old server goes, before an older
        // window can start its own again as it reconnects (#109).
        if tab.client.offered_restart() {
            args.push("--start");
        }
        if let Some(expecting) = &expecting {
            args.extend(["--force", expecting.as_str()]);
        }
        let command = servers::command(&entry, &args, Some(&entry.directory));
        let (send, done) = channel();
        std::thread::spawn(move || {
            let _ = send.send(servers::run_command(command));
        });
        self.restarting.push(Restarting {
            entry,
            runtime,
            done,
        });
    }

    /// Tells each workspace where it is, for its bar's offer of Desktop's newer Cellix where its
    /// server is older, and restarts the server of each whose offer was pressed, through
    /// Restart Workspace Server, which asks first where the server doesn't answer (#109).
    pub(crate) fn take_offers(&mut self) {
        let mut pressed = Vec::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let machine = (tab.entry.kind != Kind::Local)
                .then(|| self.library.machine_label(&tab.entry).to_owned());
            let restarting = matches!(tab.client.restart, Some(Restart::Running));
            tab.client.offer_restart(machine, restarting);
            if tab.client.take_restart_asked() {
                pressed.push(i);
            }
        }
        for i in pressed {
            self.restart_workspace_server(i, None);
        }
    }

    /// Takes the restarts that finished: says on each workspace what came of it, reconnects
    /// one that isn't connected, and asks before ending a server that doesn't answer.
    pub(crate) fn take_restarts(&mut self) {
        let mut finished = Vec::new();
        self.restarting.retain(|r| match r.done.try_recv() {
            Err(TryRecvError::Empty) => true,
            Ok(result) => {
                finished.push((r.entry.clone(), r.runtime.clone(), result));
                false
            }
            Err(TryRecvError::Disconnected) => {
                let lost = Err("the restart ended without saying".to_string());
                finished.push((r.entry.clone(), r.runtime.clone(), lost));
                false
            }
        });
        for (entry, runtime, result) in finished {
            let machine = self.library.machine_label(&entry).to_string();
            let Some(tab) = self.tabs.iter_mut().find(|t| t.entry.same_target(&entry)) else {
                continue;
            };
            match outcome(&entry, &machine, result) {
                Outcome::Hung { said, expect } => {
                    tab.client.restart = None;
                    let ends = ends(&said, &entry.name);
                    self.ask_hung(Hung::new(entry, ends, expect));
                }
                Outcome::Said {
                    note,
                    reconnect,
                    ended,
                } => {
                    tab.client.offer_finished(matches!(note, Restart::Done(_)));
                    tab.client.restart = Some(note);
                    // Followed only where its server was really ended by force, and only on the
                    // runtime that was.
                    if ended && let Some(runtime) = runtime {
                        self.following.push(Following {
                            entry,
                            runtime,
                            until: Instant::now() + FOLLOW,
                        });
                    } else if reconnect && !tab.client.live() {
                        tab.client.retry();
                    }
                }
            }
        }
        let now = Instant::now();
        let following = std::mem::take(&mut self.following);
        for follow in following {
            let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|t| t.entry.same_target(&follow.entry))
            else {
                continue;
            };
            let blocked = matches!(
                tab.client.connection_state(),
                crate::recovery::State::Blocked(_)
            );
            match follow_step(
                &follow.runtime,
                tab.client.identity(),
                blocked,
                now >= follow.until,
            ) {
                Step::Join => {
                    self.running.forget_runtime(Some(&follow.runtime));
                    tab.client.join_new_server();
                }
                Step::Keep => self.following.push(follow),
                Step::Retire => {}
            }
        }
    }

    /// Asks `hung`'s question after those already waiting; one asked again for the same
    /// workspace takes the place of its earlier one, as it names the server as it is now.
    pub(crate) fn ask_hung(&mut self, hung: Hung) {
        match self
            .hung
            .iter_mut()
            .find(|h| h.entry.same_target(&hung.entry))
        {
            Some(earlier) => *earlier = hung,
            None => self.hung.push(hung),
        }
    }

    /// The person's answer to question `id`, ending a server that doesn't answer: ended and
    /// restarted while it's still that server, or left as it is. The others still wait.
    pub(crate) fn answer_hung(&mut self, id: u64, end: bool) {
        let Some(at) = self.hung.iter().position(|h| h.id == id) else {
            return;
        };
        let hung = self.hung.remove(at);
        let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.entry.same_target(&hung.entry))
        else {
            return;
        };
        if end {
            self.restart_workspace_server(i, Some(hung.expect));
        } else {
            self.tabs[i].client.offer_finished(false);
        }
    }
}

enum Outcome {
    /// It doesn't answer: what the machine's Cellix said ending it loses, and the server as
    /// it named it.
    Hung { said: String, expect: String },
    /// What to say, whether the workspace connects again, and whether its server was ended by
    /// force.
    Said {
        note: Restart,
        reconnect: bool,
        ended: bool,
    },
}

fn outcome(entry: &Bookmark, machine: &str, result: Result<Ran, String>) -> Outcome {
    let failed = |reason: String| Outcome::Said {
        note: Restart::Failed {
            reason: without_folder(&reason),
            command: next_step(entry),
            on: match entry.kind {
                Kind::Local => "in a terminal".into(),
                _ => format!("on {machine}"),
            },
        },
        reconnect: false,
        ended: false,
    };
    match result {
        Err(why) => failed(why),
        Ok(ran) if ran.code == servers::code::DONE => {
            let said = servers::last_line(&ran.out);
            Outcome::Said {
                note: Restart::Done(done(&said)),
                reconnect: true,
                ended: said.contains("so it was ended"),
            }
        }
        // None ran: the workspace starts one as it connects.
        Ok(ran) if ran.code == servers::code::NOT_RUNNING => Outcome::Said {
            note: Restart::Done("No workspace server was running · starting one".into()),
            reconnect: true,
            ended: false,
        },
        Ok(ran) if ran.code == servers::code::HUNG => match hung_identity(&ran.out) {
            Some(expect) => Outcome::Hung {
                said: ran.said,
                expect,
            },
            // A Cellix there that doesn't name it can't be asked to end only that one.
            None => failed("The server doesn't answer".into()),
        },
        Ok(ran) if ran.said.is_empty() => failed(format!("it ended with status {}", ran.code)),
        Ok(ran) => failed(capitalized(&ran.said)),
    }
}

/// The hung server as the machine's Cellix named it, on its last line of JSON
/// (`{"hung":{"id":"PID-STARTED-SOCKET",…}}`): digits and dashes only, as it's passed on to a
/// shell there.
fn hung_identity(out: &[u8]) -> Option<String> {
    String::from_utf8_lossy(out)
        .lines()
        .rev()
        .find_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
            value.get("hung")?.get("id")?.as_str().map(str::to_owned)
        })
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit() || c == '-'))
}

/// What a done restart says came of it, from the CLI's "Restarted FOLDER…" line, in words
/// that fit the workspace's banner: the folder is the workspace's own, so it's left out.
fn done(said: &str) -> String {
    const DONE: &str = "Workspace server restarted";
    if said.contains("were lost") {
        return match said.rsplit_once("; ") {
            Some((_, kept)) if kept.ends_with("kept running") => {
                format!("{DONE} · Unsaved edits were lost; {kept}")
            }
            _ => format!("{DONE} · Unsaved edits were lost"),
        };
    }
    if let Some((_, after)) = said.split_once(" with Cellix ")
        && let Some(version) = after.split_whitespace().next()
    {
        return format!("{DONE} with Cellix {version}");
    }
    DONE.into()
}

/// What ending a server that doesn't answer loses, and what keeps running, as the machine's
/// Cellix said it ("…; helper keeps running. `cellix …`"), in Desktop's words.
fn ends(said: &str, name: &str) -> String {
    let lost = format!("Unsaved edits in {name} will be lost");
    let keeps = said
        .split_once("; ")
        .and_then(|(_, rest)| rest.split(". `").next())
        .filter(|kept| kept.ends_with("running"));
    match keeps {
        Some(kept) => format!("{lost}; {kept}."),
        None => format!("{lost}."),
    }
}

/// The CLI's reason without the folder it names, the workspace's own: "the server for
/// /w/orchard didn't step down" is "the server didn't step down".
fn without_folder(reason: &str) -> String {
    let Some(at) = reason.find(" for /") else {
        return reason.to_string();
    };
    let rest = &reason[at + 5..];
    let end = [" didn't", " doesn't", ",", ":"]
        .iter()
        .filter_map(|marker| rest.find(marker))
        .min()
        .unwrap_or(rest.len());
    format!("{}{}", &reason[..at], &rest[end..])
}

fn capitalized(said: &str) -> String {
    let mut chars = said.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The command that restarts the workspace's server on its machine: what the person runs when
/// Desktop couldn't. The plain restart, which asks there before ending one that doesn't answer,
/// never the forced one: by the time it's run, the server it would end may be another.
pub(crate) fn next_step(entry: &Bookmark) -> String {
    match entry.kind {
        Kind::Local => format!(
            "{} server restart {}",
            quote(&crate::local_cli().display().to_string()),
            quote(&entry.directory)
        ),
        // A terminal, so it can ask.
        Kind::Ssh => format!(
            "ssh -t {} {}",
            quote(&entry.host),
            quote(&format!(
                "cellix server restart {}",
                crate::bootstrap::remote_path(&entry.directory)
            ))
        ),
        _ => format!(
            "cellix server restart {}",
            crate::bootstrap::remote_path(&entry.directory)
        ),
    }
}

/// `word` as one word to a shell.
fn quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-~+=:@".contains(c))
    {
        return word.into();
    }
    format!("'{}'", word.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a restart says on the workspace's banner, from what the machine's Cellix said,
    /// short enough for its one row.
    #[test]
    fn a_restart_says_what_came_of_it() {
        assert_eq!(
            done("Restarted /w/orchard with Cellix 0.39.0 (process 12 was 9)"),
            "Workspace server restarted with Cellix 0.39.0"
        );
        assert_eq!(
            done(
                "Restarted /w/orchard: its server didn't answer, so it was ended, and the \
                 edits it hadn't saved were lost; helper kept running"
            ),
            "Workspace server restarted · Unsaved edits were lost; helper kept running"
        );
        assert_eq!(
            done("Restarted /w/orchard: its windows start the new server as they reconnect"),
            "Workspace server restarted"
        );
        assert_eq!(
            ends(
                "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                 hadn't saved; helper keeps running. `cellix server restart --force /w` ends \
                 it and starts it again",
                "Orchard"
            ),
            "Unsaved edits in Orchard will be lost; helper keeps running."
        );
        assert_eq!(
            ends(
                "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                 hadn't saved. `cellix server restart --force /w` ends it and starts it again",
                "Orchard"
            ),
            "Unsaved edits in Orchard will be lost."
        );
        assert_eq!(
            without_folder("the server for /w/my orchard didn't step down"),
            "the server didn't step down"
        );
        assert_eq!(
            without_folder("process 9, the server for /w, didn't end"),
            "process 9, the server, didn't end"
        );
        assert_eq!(without_folder("no reason here"), "no reason here");
    }

    /// When Desktop couldn't, the banner gives the command that does it there: Desktop's own
    /// CLI here, over ssh on an SSH machine, naming the folder as a shell there takes it. It's
    /// the plain restart, which asks before ending one that doesn't answer, and the banner
    /// names the machine as Desktop does (batch 5 review, B3).
    #[test]
    fn a_failed_restart_names_the_command_that_does_it_there() {
        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "~/my orchard".into(),
            ..Default::default()
        };
        assert_eq!(
            next_step(&far),
            "ssh -t far 'cellix server restart \"$HOME\"/'\\''my orchard'\\'''"
        );
        let Outcome::Said {
            note: Restart::Failed { on, command, .. },
            ..
        } = outcome(&far, "Build box", Err("no route".into()))
        else {
            panic!("not a failure")
        };
        assert_eq!(on, "on Build box");
        assert!(!command.contains("--force"), "{command}");
        let here = Bookmark {
            kind: Kind::Local,
            directory: "/w/orchard".into(),
            ..Default::default()
        };
        assert!(
            next_step(&here).ends_with(" server restart /w/orchard"),
            "{}",
            next_step(&here)
        );
    }

    fn ran(code: i32, out: &str) -> Result<Ran, String> {
        Ok(Ran {
            code,
            out: out.as_bytes().to_vec(),
            said: "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                   hadn't saved. `cellix server restart --force /w` ends it and starts it again"
                .into(),
        })
    }

    /// A server that doesn't answer is asked about by the identity the machine's Cellix gave
    /// it, which goes with the question to the end it asks for; one it didn't name can't be
    /// ended only while it's still that one, so it isn't offered (batch 5 review, B1).
    #[test]
    fn a_hung_server_is_asked_about_by_the_identity_its_machine_gave() {
        let here = Bookmark {
            kind: Kind::Local,
            directory: "/w".into(),
            ..Default::default()
        };
        let named = r#"{"hung":{"pid":9,"started":77,"socket":5,"id":"9-77-5"}}"#;
        let Outcome::Hung { expect, .. } = outcome(&here, "", ran(5, &format!("{named}\n"))) else {
            panic!("not asked")
        };
        assert_eq!(expect, "9-77-5");
        assert!(matches!(
            outcome(&here, "", ran(5, "")),
            Outcome::Said {
                note: Restart::Failed { .. },
                ..
            }
        ));
        // Only what a shell there takes as one word goes on.
        let odd = r#"{"hung":{"id":"9; rm -rf ~"}}"#;
        assert!(hung_identity(odd.as_bytes()).is_none());
    }

    /// Only a restart that really ended its server by force is followed; one that stepped
    /// down, or that found none, isn't (batch 5 review, B4).
    #[test]
    fn only_a_real_forced_end_is_followed() {
        let here = Bookmark::default();
        let ended = |out: &str| match outcome(&here, "", ran(0, out)) {
            Outcome::Said { ended, .. } => ended,
            Outcome::Hung { .. } => panic!("asked"),
        };
        assert!(ended(
            "Restarted /w: its server didn't answer, so it was ended, and the edits it hadn't \
             saved were lost\n"
        ));
        assert!(!ended(
            "Restarted /w with Cellix 0.39.0 (process 12 was 9)\n"
        ));
        assert!(!ended(
            "Restarted /w: its windows start the new server as they reconnect\n"
        ));
    }

    /// A follow acts only on the runtime that was ended: it joins the new server once refused
    /// there, and is done once the workspace is on another runtime, or out of time.
    #[test]
    fn a_follow_acts_only_on_the_runtime_that_was_ended() {
        assert_eq!(follow_step("old", Some("old"), false, false), Step::Keep);
        assert_eq!(follow_step("old", Some("old"), true, false), Step::Join);
        assert_eq!(follow_step("old", Some("new"), true, false), Step::Retire);
        assert_eq!(follow_step("old", None, true, false), Step::Retire);
        assert_eq!(follow_step("old", Some("old"), false, true), Step::Retire);
    }
}
