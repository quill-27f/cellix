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
    /// The workspace tab that asked (`Terminal::instance`): what comes of it is its alone.
    instance: u64,
    /// The runtime the workspace had as it was asked: what a forced end ended.
    runtime: Option<String>,
    /// The server a forced end was asked of, as its machine's Cellix named it.
    expect: Option<String>,
    done: Receiver<Result<Ran, String>>,
}

/// A workspace whose server was ended by force: it said no goodbye, so the workspace asks
/// again for the runtime it had, and is refused, or finds its session ended. Once it stops
/// there, on that runtime, it joins the folder's new server instead; once it's connected to
/// another, there's nothing more to follow.
pub(crate) struct Following {
    /// The workspace tab whose server was ended (`Terminal::instance`).
    instance: u64,
    pub(crate) runtime: String,
    until: Instant,
}

/// A restart waiting on the person: one that found the workspace's server not answering, or
/// one that would end what can't move to a new server. One for each such restart, each
/// answered by its own controls.
#[derive(Clone, Debug)]
pub(crate) struct Hung {
    /// Which question this is, as the dialog and the answer name it.
    pub id: u64,
    pub entry: Bookmark,
    /// What ending it loses and what keeps running, as the machine's Cellix said it; or what
    /// a restart ends, in the person's words.
    pub ends: String,
    /// The hung server, as the machine's Cellix named it: ended only while it's still that one
    /// (`cellix server restart --force --expect=ID`). Empty when it answers, and would end
    /// what can't move (`ending`).
    pub expect: String,
    /// The server answers, and stays: restarting it ends what can't move to a new one, which
    /// the person is asked about (`cellix server restart --anyway`; restart review, 3).
    pub ending: bool,
    /// The workspace tab that asked (`Terminal::instance`), and the runtime it was on then:
    /// the answer goes to that tab alone, about that server. Found by bookmark, it went to the
    /// tab opened again since, on another server (restart review, 4).
    pub instance: u64,
    pub runtime: Option<String>,
}

static ASKED: AtomicU64 = AtomicU64::new(1);

impl Hung {
    pub(crate) fn new(entry: Bookmark, ends: String, expect: String) -> Self {
        Self {
            id: ASKED.fetch_add(1, Ordering::Relaxed),
            entry,
            ends,
            expect,
            ending: false,
            instance: 0,
            runtime: None,
        }
    }

    /// The question, asked of the workspace tab `instance` about its server at `runtime`.
    pub(crate) fn asked_in(self, instance: u64, runtime: Option<String>) -> Self {
        Self {
            instance,
            runtime,
            ..self
        }
    }

    /// The question for a restart that would end `ending`, which can't move to a new server:
    /// the cause first, then what's lost, then what isn't. The names are the server's, their
    /// apostrophes made Desktop's own.
    pub(crate) fn ending(entry: Bookmark, ending: &[String]) -> Self {
        let names: Vec<String> = ending.iter().map(|name| curled(name)).collect();
        let list = and_list(&names);
        let mut first = list.chars();
        let list = first
            .next()
            .map(|c| c.to_uppercase().chain(first).collect::<String>())
            .unwrap_or_default();
        let them = if names.len() == 1 { "it" } else { "them" };
        let ends = format!(
            "{list} can’t move to the new server, so restarting ends {them}. Everything else \
             moves."
        );
        Self {
            ending: true,
            ..Self::new(entry, ends, String::new())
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
    state: crate::recovery::State,
    expired: bool,
) -> Step {
    use crate::recovery::{Failure, State};
    // Joined only once refused on the runtime that was ended, or told its session there ended:
    // any other failure, as a host key that changed, joined a new server without the old one's
    // pin, and out of time is out of time whatever it's blocked by (restart review, 4).
    let refused = matches!(
        state,
        State::Blocked(Failure::Missing | Failure::Mismatch | Failure::Ended)
    );
    if identity != Some(runtime) || expired {
        Step::Retire
    } else if refused {
        Step::Join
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
        let Some(tab) = self.tabs.get(i) else {
            return;
        };
        let runtime = tab.client.identity().map(str::to_owned);
        self.restart_with(i, restart_flags(expect.as_deref(), false), expect, runtime);
    }

    fn restart_with(
        &mut self,
        i: usize,
        flags: Vec<String>,
        expect: Option<String>,
        runtime: Option<String>,
    ) {
        if !self.can_restart_server(i) {
            return;
        }
        let tab = &mut self.tabs[i];
        let entry = tab.entry.clone();
        if self.restarting.iter().any(|r| r.entry.same_target(&entry)) {
            return;
        }
        tab.client.restart = Some(Restart::Running);
        let instance = tab.client.instance();
        let mut args: Vec<&str> = vec!["restart"];
        args.extend(flags.iter().map(String::as_str));
        // The offer's starts Desktop's own Cellix as the old server goes, before an older
        // window can start its own again as it reconnects (#109).
        if tab.client.offered_restart() {
            args.push("--start");
        }
        // Only the server this window reached, by its runtime, and in the folder it named as
        // it was welcomed: a bookmark's link repointed since names another workspace, which
        // the bookmark's own spelling would restart (Codex's restart review, 2).
        let reached = runtime
            .as_ref()
            .map(|runtime| format!("--runtime={runtime}"));
        args.extend(reached.as_deref());
        let folder = tab.client.connected_folder();
        let folder = folder.as_deref().unwrap_or(&entry.directory);
        let command = servers::command(&entry, &args, Some(folder));
        let (send, done) = channel();
        std::thread::spawn(move || {
            let _ = send.send(servers::run_command(command));
        });
        self.restarting.push(Restarting {
            entry,
            instance,
            runtime,
            expect,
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
                finished.push((
                    r.entry.clone(),
                    r.instance,
                    r.runtime.clone(),
                    r.expect.clone(),
                    result,
                ));
                false
            }
            Err(TryRecvError::Disconnected) => {
                let lost = Err("the restart ended without saying".to_string());
                finished.push((
                    r.entry.clone(),
                    r.instance,
                    r.runtime.clone(),
                    r.expect.clone(),
                    lost,
                ));
                false
            }
        });
        for (entry, instance, runtime, expect, result) in finished {
            let machine = self.library.machine_label(&entry).to_string();
            // Only the tab that asked: one opened again since never asked.
            let Some(tab) = self
                .tabs
                .iter_mut()
                .find(|t| t.client.instance() == instance)
            else {
                continue;
            };
            match outcome(&entry, &machine, result, expect.as_deref()) {
                Outcome::Hung { said, expect } => {
                    tab.client.restart = None;
                    let ends = ends(&said, &entry.name);
                    self.ask_hung(Hung::new(entry, ends, expect).asked_in(instance, runtime));
                }
                Outcome::Ending(ending) => {
                    tab.client.restart = None;
                    self.ask_hung(Hung::ending(entry, &ending).asked_in(instance, runtime));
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
                            instance,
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
                .find(|t| t.client.instance() == follow.instance)
            else {
                continue;
            };
            match follow_step(
                &follow.runtime,
                tab.client.identity(),
                tab.client.connection_state(),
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
        // Only in the tab that asked, about the server it was on then: the runtime isn't
        // looked at again now (restart review, 4).
        let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.client.instance() == hung.instance)
        else {
            return;
        };
        if end {
            let expect = (!hung.ending).then_some(hung.expect);
            let flags = restart_flags(expect.as_deref(), hung.ending);
            self.restart_with(i, flags, expect, hung.runtime);
        } else {
            self.tabs[i].client.offer_finished(false);
        }
    }
}

/// What `cellix server restart` is told: to end a server that doesn't answer only while it's
/// still `expect`, or to end what can't move to a new server (`ending`).
fn restart_flags(expect: Option<&str>, ending: bool) -> Vec<String> {
    match expect {
        Some(id) => vec!["--force".to_string(), format!("--expect={id}")],
        None if ending => vec!["--anyway".to_string()],
        None => Vec::new(),
    }
}

enum Outcome {
    /// It doesn't answer: what the machine's Cellix said ending it loses, and the server as
    /// it named it.
    Hung { said: String, expect: String },
    /// It answers and stays: restarting it ends these, which can't move to a new server.
    Ending(Vec<String>),
    /// What to say, whether the workspace connects again, and whether its server was ended by
    /// force.
    Said {
        note: Restart,
        reconnect: bool,
        ended: bool,
    },
}

fn outcome(
    entry: &Bookmark,
    machine: &str,
    result: Result<Ran, String>,
    expect: Option<&str>,
) -> Outcome {
    // Known only from what the machine's Cellix said for a program, of the server asked about,
    // whatever came of the restart after: a forced end is only ever asked of one by its name.
    let ended = result
        .as_ref()
        .ok()
        .and_then(|ran| ended_named(&ran.out))
        .is_some_and(|id| expect == Some(id.as_str()));
    let failed = |reason: String| Outcome::Said {
        note: Restart::Failed {
            reason: without_folder(&reason),
            command: next_step(entry),
            // An SSH machine's command is `ssh`, run here (restart review, 6).
            on: match entry.kind {
                Kind::Local | Kind::Ssh => "in a terminal".into(),
                _ => format!("on {machine}"),
            },
        },
        reconnect: false,
        ended,
    };
    match result {
        Err(why) => failed(why),
        Ok(ran) if ran.code == servers::code::DONE => Outcome::Said {
            note: Restart::Done(done(restarted_named(&ran.out), ended)),
            reconnect: true,
            ended,
        },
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
        Ok(ran) if ran.code == servers::code::STAYING => match ending_named(&ran.out) {
            Some(ending) => Outcome::Ending(ending),
            None => failed(capitalized(&ran.said)),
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

/// The server a restart ended by force, as the machine's Cellix named it on a line of JSON as
/// it did (`{"ended":{"id":"PID-STARTED-SOCKET"}}`).
fn ended_named(out: &[u8]) -> Option<String> {
    String::from_utf8_lossy(out).lines().rev().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
        value.get("ended")?.get("id")?.as_str().map(str::to_owned)
    })
}

/// What a done restart said of itself on its line of JSON
/// (`{"restarted":{"version":"0.39.1","keeps":["helper"]}}`): the version the new server runs,
/// where it was started then, and what kept running.
fn restarted_named(out: &[u8]) -> (Option<String>, Vec<String>) {
    let said = String::from_utf8_lossy(out).lines().rev().find_map(|line| {
        let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
        value.get("restarted").cloned()
    });
    let Some(said) = said else {
        return (None, Vec::new());
    };
    let version = said
        .get("version")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let keeps = said
        .get("keeps")
        .and_then(|k| k.as_array())
        .map(|names| {
            names
                .iter()
                .filter_map(|n| n.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    (version, keeps)
}

/// What a restart would end, as the machine's Cellix named it on its last line of JSON
/// (`{"ending":["Claude Code's conversation in api", …]}`).
fn ending_named(out: &[u8]) -> Option<Vec<String>> {
    String::from_utf8_lossy(out)
        .lines()
        .rev()
        .find_map(|line| {
            let value: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
            let names = value.get("ending")?.as_array()?;
            names
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        })
        .filter(|names| !names.is_empty())
}

/// Names in a line of words: "A", "A and B", "A, B and C".
/// `'` between two letters as a typographic apostrophe, as Desktop's own words have it; any
/// other is part of a name and kept.
fn curled(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    (0..chars.len())
        .map(|i| {
            let between = i > 0
                && chars[i - 1].is_alphabetic()
                && chars.get(i + 1).is_some_and(|c| c.is_alphabetic());
            if chars[i] == '\'' && between {
                '’'
            } else {
                chars[i]
            }
        })
        .collect()
}

fn and_list(names: &[String]) -> String {
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// What a done restart says came of it, in words that fit the workspace's banner, from what
/// the CLI said of it for a program (`restarted_named`) and whether it ended the server by
/// force, losing its edits: never from the words of its "Restarted FOLDER…" line, where the
/// folder's own name could say anything (restart review, 5).
fn done((version, keeps): (Option<String>, Vec<String>), ended: bool) -> String {
    const DONE: &str = "Workspace server restarted";
    if ended {
        return match keeps.len() {
            0 => format!("{DONE} · Unsaved edits were lost"),
            _ => format!(
                "{DONE} · Unsaved edits were lost; {} kept running",
                and_list(&keeps)
            ),
        };
    }
    match version {
        Some(version) => format!("{DONE} with Cellix {version}"),
        None => DONE.into(),
    }
}

/// What ending a server that doesn't answer loses, and what keeps running, as the machine's
/// Cellix said it ("…; helper keeps running. `cellix …`"), in Desktop's words.
fn ends(said: &str, name: &str) -> String {
    // A hung server can't say what runs in it alone: that it may end is said all the same.
    let lost = format!(
        "Unsaved edits in {name} will be lost, and so will any agent’s conversation or terminal \
         that runs in the server itself"
    );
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

/// What restarts the server for `directory` in a shell on its machine: with the Cellix this
/// Desktop installed there, which is often the only one, as it's put on no PATH, then with the
/// one on the PATH.
fn remote_restart(directory: &str) -> String {
    format!(
        "for c in \"$HOME\"/.local/share/cellix/desktop/v{}/*/cellix \"$(command -v cellix)\"; do \
         [ -x \"$c\" ] && exec \"$c\" server restart -- {}; done; \
         echo 'cellix is not installed here' >&2; exit 127",
        env!("CARGO_PKG_VERSION"),
        crate::bootstrap::remote_path(directory)
    )
}

/// The command that restarts the workspace's server on its machine: what the person runs when
/// Desktop couldn't. The plain restart, which asks there before ending one that doesn't answer,
/// never the forced one: by the time it's run, the server it would end may be another.
pub(crate) fn next_step(entry: &Bookmark) -> String {
    match entry.kind {
        Kind::Local => format!(
            "{} server restart -- {}",
            quote(&crate::local_cli().display().to_string()),
            quote(&entry.directory)
        ),
        // A terminal, so it can ask.
        Kind::Ssh => format!(
            "ssh -t {} {}",
            quote(&entry.host),
            quote(&remote_restart(&entry.directory))
        ),
        _ => remote_restart(&entry.directory),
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
            done((Some("0.39.0".into()), Vec::new()), false),
            "Workspace server restarted with Cellix 0.39.0"
        );
        assert_eq!(
            done((None, vec!["helper".into()]), true),
            "Workspace server restarted · Unsaved edits were lost; helper kept running"
        );
        assert_eq!(
            done((None, vec!["helper".into(), "build".into()]), true),
            "Workspace server restarted · Unsaved edits were lost; helper and build kept running"
        );
        assert_eq!(
            done((None, Vec::new()), false),
            "Workspace server restarted"
        );
        assert_eq!(
            ends(
                "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                 hadn't saved; helper keeps running. `cellix server restart --force /w` ends \
                 it and starts it again",
                "Orchard"
            ),
            "Unsaved edits in Orchard will be lost, and so will any agent’s conversation or \
             terminal that runs in the server itself; helper keeps running."
        );
        assert_eq!(
            ends(
                "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                 hadn't saved, and ends any agent's conversation over ACP or terminal no host \
                 holds; helper keeps running. `cellix server restart --force /w` ends it and \
                 starts it again",
                "Orchard"
            ),
            "Unsaved edits in Orchard will be lost, and so will any agent’s conversation or \
             terminal that runs in the server itself; helper keeps running."
        );
        assert_eq!(
            ends(
                "the server for /w (process 9) doesn't answer. Ending it loses the edits it \
                 hadn't saved. `cellix server restart --force /w` ends it and starts it again",
                "Orchard"
            ),
            "Unsaved edits in Orchard will be lost, and so will any agent’s conversation or \
             terminal that runs in the server itself."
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
    /// the plain restart, which asks before ending one that doesn't answer (batch 5 review, B3).
    /// An SSH machine's command starts with `ssh`, so it's run in a terminal here, as the
    /// banner now says: it said to run it on the machine (restart review, 6). There, the Cellix
    /// Desktop installed is tried first, as it can be the only one: a machine Desktop installed
    /// it on has no `cellix` on its PATH.
    #[test]
    fn a_failed_restart_names_the_command_that_does_it_there() {
        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "~/my orchard".into(),
            ..Default::default()
        };
        let there = remote_restart("~/my orchard");
        assert_eq!(next_step(&far), format!("ssh -t far {}", quote(&there)));
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            there.starts_with(&format!(
                "for c in \"$HOME\"/.local/share/cellix/desktop/v{version}/*/cellix \"$(command -v cellix)\"; do"
            )),
            "{there}"
        );
        assert!(
            there.contains("exec \"$c\" server restart -- \"$HOME\"/'my orchard'"),
            "{there}"
        );
        let Outcome::Said {
            note: Restart::Failed { on, command, .. },
            ..
        } = outcome(&far, "Build box", Err("no route".into()), None)
        else {
            panic!("not a failure")
        };
        assert_eq!(on, "in a terminal", "an ssh command is run here");
        assert!(!command.contains("--force"), "{command}");
        let vitrine = Bookmark {
            kind: Kind::Vitrine,
            directory: "~/my orchard".into(),
            ..Default::default()
        };
        assert_eq!(next_step(&vitrine), there);
        let Outcome::Said {
            note: Restart::Failed { on, .. },
            ..
        } = outcome(&vitrine, "Build box", Err("no route".into()), None)
        else {
            panic!("not a failure")
        };
        assert_eq!(on, "on Build box");
        let here = Bookmark {
            kind: Kind::Local,
            directory: "/w/orchard".into(),
            ..Default::default()
        };
        assert!(
            next_step(&here).ends_with(" server restart -- /w/orchard"),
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
        let Outcome::Hung { expect, .. } = outcome(&here, "", ran(5, &format!("{named}\n")), None)
        else {
            panic!("not asked")
        };
        assert_eq!(expect, "9-77-5");
        assert!(matches!(
            outcome(&here, "", ran(5, ""), None),
            Outcome::Said {
                note: Restart::Failed { .. },
                ..
            }
        ));
        // Only what a shell there takes as one word goes on.
        let odd = r#"{"hung":{"id":"9; rm -rf ~"}}"#;
        assert!(hung_identity(odd.as_bytes()).is_none());
    }

    /// A name's apostrophe between letters reads as Desktop's own words do; a quote that's
    /// part of a name stays as it is, and so does a lone name made the sentence's start.
    #[test]
    fn what_ends_reads_as_desktops_own_words() {
        assert_eq!(
            curled("Claude Code's conversation"),
            "Claude Code’s conversation"
        );
        assert_eq!(curled("vim in 'notes' 2"), "vim in 'notes' 2");
        let one = Hung::ending(Bookmark::default(), &["the shell in Terminal 2".into()]);
        assert_eq!(
            one.ends,
            "The shell in Terminal 2 can’t move to the new server, so restarting ends it. \
             Everything else moves."
        );
    }

    /// What came of a restart is read from what the machine's Cellix said of it for a program,
    /// never from its words: a folder named "so it was ended" was taken for a server ended by
    /// force, and one named "were lost" for lost edits. A server ended by force is known though
    /// the restart then failed, and only as the one asked about; only that is followed (batch 5
    /// review, B4; restart review, 5).
    #[test]
    fn only_a_real_forced_end_is_followed() {
        let at = |folder: &str| Bookmark {
            kind: Kind::Local,
            directory: folder.into(),
            ..Default::default()
        };
        let said = |code: i32, out: &str| {
            Ok(Ran {
                code,
                out: out.as_bytes().to_vec(),
                said: "the new server couldn't be reached".into(),
            })
        };
        let done = r#"{"restarted":{"version":null,"keeps":[]}}"#;
        for folder in [
            "/w/so it was ended",
            "/w/edits were lost; helper kept running",
        ] {
            let out = format!(
                "{done}\nRestarted {folder}: its windows start the new server as they reconnect\n"
            );
            let Outcome::Said {
                note: Restart::Done(note),
                ended,
                ..
            } = outcome(&at(folder), "", said(0, &out), None)
            else {
                panic!("not done")
            };
            assert!(!ended, "{folder} was taken for a server ended by force");
            assert_eq!(note, "Workspace server restarted", "{folder}");
        }
        let ended = r#"{"ended":{"id":"9-77-5"}}"#;
        let kept = r#"{"restarted":{"version":null,"keeps":["helper"]}}"#;
        let out = format!("{ended}\n{kept}\nRestarted /w\n");
        let Outcome::Said {
            note: Restart::Done(note),
            ended: true,
            ..
        } = outcome(&at("/w"), "", said(0, &out), Some("9-77-5"))
        else {
            panic!("a forced end wasn't known")
        };
        assert_eq!(
            note,
            "Workspace server restarted · Unsaved edits were lost; helper kept running"
        );
        // Ended, then its replacement couldn't be reached: the end is known all the same.
        let Outcome::Said {
            note: Restart::Failed { .. },
            ended,
            ..
        } = outcome(
            &at("/w"),
            "",
            said(1, &format!("{ended}\n")),
            Some("9-77-5"),
        )
        else {
            panic!("not a failure")
        };
        assert!(
            ended,
            "a server ended before the restart failed wasn't known as ended"
        );
        // Another than the one asked about is never taken for it.
        let Outcome::Said { ended, .. } = outcome(
            &at("/w"),
            "",
            said(1, &format!("{ended}\n")),
            Some("9-77-6"),
        ) else {
            panic!("not a failure")
        };
        assert!(!ended);
        let newer = r#"{"restarted":{"version":"0.39.1","keeps":[]}}"#;
        let Outcome::Said {
            note: Restart::Done(note),
            ended: false,
            ..
        } = outcome(
            &at("/w/with Cellix 9.9.9"),
            "",
            said(0, &format!("{newer}\nRestarted /w/with Cellix 9.9.9\n")),
            None,
        )
        else {
            panic!("not done")
        };
        assert_eq!(note, "Workspace server restarted with Cellix 0.39.1");
    }

    /// A follow acts only on the runtime that was ended: it joins the new server once refused
    /// there, and is done once the workspace is on another runtime, or out of time.
    #[test]
    fn a_follow_acts_only_on_the_runtime_that_was_ended() {
        use crate::recovery::{Failure, State};
        let refused = State::Blocked(Failure::Mismatch);
        assert_eq!(
            follow_step("old", Some("old"), State::Retrying, false),
            Step::Keep
        );
        for refused in [Failure::Mismatch, Failure::Missing, Failure::Ended] {
            assert_eq!(
                follow_step("old", Some("old"), State::Blocked(refused), false),
                Step::Join
            );
        }
        assert_eq!(
            follow_step("old", Some("new"), refused, false),
            Step::Retire
        );
        assert_eq!(follow_step("old", None, refused, false), Step::Retire);
        assert_eq!(
            follow_step("old", Some("old"), State::Retrying, true),
            Step::Retire
        );
        // Out of time first, whatever it's blocked by (restart review, 4).
        assert_eq!(follow_step("old", Some("old"), refused, true), Step::Retire);
        // Only a refusal of the old runtime, or its end, joins: any other failure, as a host
        // key that changed, joined the new server without the old one's pin.
        for other in [Failure::HostKey, Failure::Network, Failure::Authentication] {
            assert_eq!(
                follow_step("old", Some("old"), State::Blocked(other), false),
                Step::Keep,
                "{other:?}"
            );
        }
    }
}
