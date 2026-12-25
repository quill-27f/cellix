//! What a workspace's server started or joined, from before it runs until its end is proven.
//!
//! The folder's broker starts agents on a thread of its own, and the workspace joined them on its
//! loop when it was told: in between nobody listed one, nor ended it at a stop, and it ran on with
//! no server (#347). So each host has one entry here, behind one lock, known by the token its start
//! made for it and its socket, never by who holds an old path now. Connections are made off the
//! loop, and handed over; whoever comes first takes one, and nobody else does. None is made
//! before there's a workspace to read it: a host holds its program back for a connection that
//! falls behind, and then lets that go, so one kept unread would stall an agent with no window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use crate::hold::Held;

/// How long a workspace waits, as it opens and before any window, for all the hosts left running
/// together to answer.
pub(crate) const FIRST_SCAN: Duration = Duration::from_secs(2);
/// How often one that doesn't answer is tried again.
const AGAIN: Duration = Duration::from_secs(1);
/// How often it's looked at whether the host of one without a connection is gone.
const LOOK: Duration = Duration::from_millis(500);

/// Which launch: its host's socket, and the token its start made, which one from before tokens
/// hasn't.
pub(crate) type Host = (PathBuf, Option<String>);

enum State {
    /// Its name is reserved, or about to be, and it may run any moment.
    Starting,
    /// It may run, and has no connection here: a thread tries it again.
    Uncertain { trying: bool },
    /// It answered, on this connection, which the workspace hasn't taken yet.
    Ready(Held),
    /// It's in the side pane.
    Held,
    /// Its tab was closed on purpose, and its end isn't proven yet: never joined again.
    Closing,
}

/// Whether launches may begin, as a stop decides (#347's gate). A stop is known by its own number,
/// which no other has: a later one can't open what this one shut.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Gate {
    #[default]
    Open,
    /// The stop of this number looks at what runs: nothing new begins meanwhile.
    Shut(u64),
    /// A stop was decided: it opens again only where what the server holds can't be kept
    /// (`Ledger::reopen`).
    Over,
}

/// One that may run and that no tab here shows, as a stop has to name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Left {
    /// `Ledger::public`.
    pub id: String,
    pub name: String,
    /// It hasn't been heard to have started yet; else it doesn't answer.
    pub starting: bool,
    /// Its token, to tie what's said of it to it: its own, and never listed. None where nothing
    /// was spawned yet: once a stop is decided, nothing of it runs (`Launch::spawns`).
    pub launch: Option<String>,
    /// `Entry::aside`: nothing here waits for it any more.
    pub aside: bool,
}

/// Why a stop wasn't decided, nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Undecided {
    /// One answered since it was looked: it gets its tab first, or it wouldn't be told to stop.
    Answered,
    /// It isn't this stop's turn, or what there is isn't what was agreed to.
    Changed,
}

struct Entry {
    /// What it's known by to people and commands, for as long as this server lives: never its
    /// token, which is its own.
    id: u64,
    name: String,
    host: Option<Host>,
    state: State,
    /// Whether it ran before this workspace opened.
    before: bool,
    /// Its host is gone and its record put aside to be resumed (`hold::left_aside`): it keeps no
    /// server alive any more, and isn't tried again, but its end isn't proven either, so it's
    /// still named where a stop asks what may run (claude-1's ruling).
    aside: bool,
    /// How often its connection here was lost with no end heard. Part of what it's known by: a
    /// stop agreed to while it was held never covers it once it may be out of reach, where one
    /// that's reached at last stays the same (codex-review on #347's gate).
    lost: u32,
}

#[derive(Default)]
struct Entries {
    last: u64,
    gate: Gate,
    /// Whether a workspace is open, which takes what answers.
    open: bool,
    /// When it was last looked at which hosts are gone.
    looked: Option<Instant>,
    all: Vec<Entry>,
}

impl Entries {
    fn add(&mut self, name: &str, host: Option<Host>, state: State, before: bool) -> u64 {
        self.last += 1;
        self.all.push(Entry {
            id: self.last,
            name: name.to_string(),
            host,
            state,
            before,
            aside: false,
            lost: 0,
        });
        self.last
    }

    fn at(&mut self, id: u64) -> Option<&mut Entry> {
        self.all.iter_mut().find(|entry| entry.id == id)
    }

    fn of(&self, host: &Host) -> Option<&Entry> {
        (self.all.iter()).find(|entry| entry.host.as_ref() == Some(host))
    }

    /// Those a stop must name: not one whose tab was closed on purpose, which was told to stop
    /// then, nor one from before tokens, which no stop ends. One whose record was put aside is, as
    /// its end isn't proven, though nothing waits for it (`aside`; codex-review on #347's gate, 7).
    fn left(&self) -> Vec<Left> {
        (self.all.iter())
            .filter(|entry| !matches!(entry.state, State::Held | State::Closing))
            .filter(|entry| entry.host.as_ref().is_none_or(|(_, token)| token.is_some()))
            .map(|entry| Left {
                id: public(entry),
                name: entry.name.clone(),
                starting: matches!(entry.state, State::Starting),
                launch: entry.host.as_ref().and_then(|(_, token)| token.clone()),
                aside: entry.aside,
            })
            .collect()
    }

    /// Looks, now and then, which hosts are gone of those no tab here shows: also with no
    /// workspace open yet, which asks only `unsettled` (codex-review on #347's ledger, 2). A
    /// connection made before its host went is let go with it, or it would be joined dead.
    fn look(&mut self) {
        if self.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return;
        }
        self.looked = Some(Instant::now());
        self.all.retain_mut(|entry| {
            let Some(host) = &entry.host else {
                return true;
            };
            if entry.aside || matches!(entry.state, State::Starting | State::Held) {
                return true;
            }
            if over_and_gone(host) {
                return false;
            }
            if let (socket, Some(token)) = host
                && crate::hold::left_aside(socket, token)
            {
                entry.aside = true;
                if matches!(entry.state, State::Ready(_)) {
                    entry.state = State::Uncertain { trying: false };
                }
            }
            true
        });
    }
}

/// Shared by the folder's broker and its workspace.
#[derive(Clone, Default)]
pub(crate) struct Ledger(Arc<Mutex<Entries>>);

/// A host that answered, taken for the side pane.
pub(crate) struct Ready {
    pub id: u64,
    pub name: String,
    pub host: Host,
    pub held: Held,
    /// Whether it ran before this workspace opened.
    pub before: bool,
}

/// A tab here whose program a host holds, as `Ledger::settle` looks at it.
pub(crate) struct Tab {
    pub name: String,
    pub host: Host,
    /// Its connection went, or its program ended.
    pub exited: bool,
    /// Its program is known to have ended.
    pub ended: bool,
}

impl Ledger {
    fn entries(&self) -> MutexGuard<'_, Entries> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A launch of `name` about to begin: refused, in words, while a stop decides or once one
    /// has.
    pub(crate) fn begin(&self, name: &str) -> std::io::Result<Launch> {
        let id = {
            let mut entries = self.entries();
            may_start(entries.gate)?;
            entries.add(name, None, State::Starting, false)
        };
        Ok(Launch {
            ledger: self.clone(),
            id,
            over: false,
        })
    }

    /// Whether a launch could begin now, for one that has something to write first.
    pub(crate) fn may_begin(&self) -> std::io::Result<()> {
        may_start(self.entries().gate)
    }

    /// The stop `stop` begins to decide: nothing new starts from here. Says whether it's this
    /// one's turn: another may be deciding.
    pub(crate) fn shut(&self, stop: u64) -> bool {
        let mut entries = self.entries();
        match entries.gate {
            Gate::Open => entries.gate = Gate::Shut(stop),
            Gate::Shut(whose) => return whose == stop,
            Gate::Over => return false,
        }
        true
    }

    /// The stop `stop` came to nothing: launches may begin again. Another's gate stays as it is.
    pub(crate) fn open(&self, stop: u64) {
        let mut entries = self.entries();
        if entries.gate == Gate::Shut(stop) {
            entries.gate = Gate::Open;
        }
    }

    /// Decides the stop `stop`, in one step with the look at what may run and no tab shows: where
    /// `agreed` says that's what was agreed to, nothing starts here any more, not even what was
    /// let in and hasn't been spawned (`Launch::spawns`), and it's told whom it went through
    /// without. Else nothing changes: also where one answered since, whose connection nobody has
    /// taken, as it's told to stop only on that (codex-review on #347's gate, 3).
    pub(crate) fn commit(
        &self,
        stop: u64,
        agreed: impl FnOnce(&[Left]) -> bool,
    ) -> Result<Vec<Left>, Undecided> {
        #[cfg(test)]
        happens(&BEFORE_COMMIT);
        let mut entries = self.entries();
        let left = entries.left();
        if entries.gate != Gate::Shut(stop) {
            return Err(Undecided::Changed);
        }
        if (entries.all.iter()).any(|entry| matches!(entry.state, State::Ready(_))) {
            return Err(Undecided::Answered);
        }
        if !agreed(&left) {
            return Err(Undecided::Changed);
        }
        entries.gate = Gate::Over;
        Ok(left)
    }

    /// The stop that was decided comes to nothing after all, as what the server holds couldn't be
    /// kept: launches may begin again. Only before anything was told to stop.
    pub(crate) fn reopen(&self) {
        self.entries().gate = Gate::Open;
    }

    /// The server ends, whatever asked it to: nothing it let in is spawned any more.
    pub(crate) fn ends(&self) {
        self.entries().gate = Gate::Over;
    }

    /// What may run and no tab here shows (`Left`).
    pub(crate) fn left(&self) -> Vec<Left> {
        let left = self.entries().left();
        #[cfg(test)]
        happens(&AFTER_LOOK);
        left
    }

    /// `public` for each of `hosts`, and `left`, in one look: read apart, a launch begun between
    /// was agreed to by its number and never named (codex-review on #347's gate, 1).
    pub(crate) fn listed(&self, hosts: &[Option<Host>]) -> (Vec<Option<String>>, Vec<Left>) {
        let listed = {
            let entries = self.entries();
            let known = |host: &Option<Host>| {
                let entry = entries.of(host.as_ref()?)?;
                Some(public(entry))
            };
            (hosts.iter().map(known).collect(), entries.left())
        };
        #[cfg(test)]
        happens(&AFTER_LOOK);
        listed
    }

    /// What the launch at `host` is known by in a listing, the same from before it runs until its
    /// end, but for a connection lost (`Entry::lost`): never its token, which is its own.
    #[cfg(test)]
    pub(crate) fn public(&self, host: &Host) -> Option<String> {
        self.entries().of(host).map(public)
    }

    /// Whether anything may run that no tab here shows, and the server stays for: not one whose
    /// host is gone with its record put aside, or a single `kill -9` kept a server for good.
    pub(crate) fn unsettled(&self) -> bool {
        let mut entries = self.entries();
        entries.look();
        (entries.all.iter()).any(|entry| !entry.aside && !matches!(entry.state, State::Held))
    }

    /// Has the host of `name` answer now, on a connection of its own.
    #[cfg(test)]
    pub(crate) fn answers_now(&self, name: &str) {
        let (id, host) = {
            let entries = self.entries();
            let entry = entries.all.iter().find(|entry| entry.name == name).unwrap();
            (entry.id, entry.host.clone().unwrap())
        };
        self.answered(id, connect(&host).unwrap());
    }

    /// Whether there's nothing here at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries().all.is_empty()
    }

    /// Whether the host kept as `key`, its socket's stem, may still come to the side pane.
    pub(crate) fn awaits(&self, key: &str) -> bool {
        (self.entries().all.iter()).any(|entry| {
            !entry.aside
                && !matches!(entry.state, State::Held | State::Closing)
                && (entry.host.as_ref())
                    .and_then(|(socket, _)| socket.file_stem())
                    .is_some_and(|stem| stem == key)
        })
    }

    /// For the open workspace: enters the hosts `found` running that aren't known yet, by their
    /// names, and connects to all that have no connection at once, off this thread. Those that
    /// answer are `Ready`; the others are tried on. `before` says they ran before it opened.
    pub(crate) fn enter(&self, found: &[(String, PathBuf)], before: bool) {
        self.entries().open = true;
        for (name, socket) in found {
            if !socket.parent().is_some_and(crate::hold::own_store) {
                continue;
            }
            // One whose notes can't be read can't be told from another: it's left as it is.
            let Ok(token) = crate::hold::token_of(socket) else {
                continue;
            };
            let host = (socket.clone(), token);
            let mut entries = self.entries();
            // One the broker started before the workspace opened ran before it, too.
            if let Some(entry) = (entries.all.iter_mut()).find(|e| e.host.as_ref() == Some(&host)) {
                entry.before |= before;
                continue;
            }
            entries.add(name, Some(host), State::Uncertain { trying: false }, before);
        }
        let waiting: Vec<_> = (self.entries().all.iter())
            .filter(|entry| matches!(entry.state, State::Uncertain { trying: false }))
            .map(|entry| entry.id)
            .collect();
        for id in waiting {
            self.try_again(id);
        }
    }

    /// `enter`, waiting up to `within`, for all together, until each has answered.
    pub(crate) fn scan(&self, found: &[(String, PathBuf)], within: Duration) {
        self.enter(found, true);
        let began = Instant::now();
        let silent = || {
            let entries = self.entries();
            (entries.all.iter()).any(|entry| {
                matches!(entry.state, State::Uncertain { .. })
                    && (entry.host.as_ref())
                        .is_some_and(|(at, _)| found.iter().any(|(_, socket)| socket == at))
            })
        };
        while silent() && began.elapsed() < within {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Takes what answered, for the side pane: nobody else can. Each is `joined` once it's there.
    pub(crate) fn take(&self) -> Vec<Ready> {
        let mut entries = self.entries();
        let mut taken = Vec::new();
        for entry in &mut entries.all {
            let Some(host) = entry.host.clone() else {
                continue;
            };
            if !matches!(entry.state, State::Ready(_)) {
                continue;
            }
            // Until it's joined it counts as one that may run.
            let state = std::mem::replace(&mut entry.state, State::Uncertain { trying: true });
            if let State::Ready(held) = state {
                taken.push(Ready {
                    id: entry.id,
                    name: entry.name.clone(),
                    host,
                    held,
                    before: entry.before,
                });
            }
        }
        taken
    }

    /// What was taken as `id` is in the side pane.
    pub(crate) fn joined(&self, id: u64) {
        if let Some(entry) = self.entries().at(id) {
            entry.state = State::Held;
        }
    }

    /// What was taken as `id` couldn't be shown: it runs all the same.
    pub(crate) fn not_joined(&self, id: u64) {
        self.uncertain(id);
    }

    /// It may run, with no connection here. One from before tokens is forgotten: nothing at its
    /// path later proves which launch that is, so it's known by its socket alone, as before
    /// (`hold::left_running`).
    fn uncertain(&self, id: u64) {
        {
            let mut entries = self.entries();
            let Some(entry) = entries.at(id) else {
                return;
            };
            if entry.host.as_ref().is_some_and(|host| host.1.is_none()) {
                entries.all.retain(|entry| entry.id != id);
                return;
            }
            entry.state = State::Uncertain { trying: false };
        }
        self.try_again(id);
    }

    /// Squares the ledger with the side pane's `tabs`, with those `closed` on purpose since the
    /// last look, and with those `let_go`, whose end was heard there. An entry goes only once that
    /// was heard on the workspace's own connection. The broker, which only watches, may hear it
    /// first: that proves the program ended, but its host waits with what it last printed for
    /// somebody to read that, so it's joined all the same (codex-review on #347). One whose
    /// connection only went is tried again.
    pub(crate) fn settle(&self, tabs: &[Tab], closed: &[Host], let_go: &[Host]) {
        let mut lost = Vec::new();
        {
            let mut entries = self.entries();
            entries.open = true;
            for tab in tabs {
                if !tab.exited && entries.of(&tab.host).is_none() {
                    entries.add(&tab.name, Some(tab.host.clone()), State::Held, false);
                }
            }
            entries.all.retain_mut(|entry| {
                let Some(host) = &entry.host else {
                    return true;
                };
                let tab = tabs.iter().find(|tab| tab.host == *host);
                let released = tab.is_some_and(|tab| tab.ended)
                    || let_go.contains(host)
                    || (matches!(entry.state, State::Uncertain { .. } | State::Closing)
                        && over_and_gone(host));
                if released {
                    return false;
                }
                // Nobody can say later whether one from before tokens ended (`uncertain`).
                if tab.is_none_or(|tab| tab.exited)
                    && host.1.is_none()
                    && matches!(entry.state, State::Held)
                {
                    return false;
                }
                let on_purpose = closed.contains(host);
                match &entry.state {
                    State::Closing | State::Starting => {}
                    _ if on_purpose => entry.state = State::Closing,
                    State::Held if tab.is_none_or(|tab| tab.exited) => {
                        entry.state = State::Uncertain { trying: false };
                        entry.lost += 1;
                        lost.push(entry.id);
                    }
                    // A thread that couldn't be had is asked for again.
                    State::Uncertain { trying: false } => lost.push(entry.id),
                    _ => {}
                }
                true
            });
            entries.look();
        }
        for id in lost {
            self.try_again(id);
        }
    }

    /// Tries the host of `id` until it answers, is known to have ended or is no longer looked
    /// for, on a thread of its own, once a workspace is open. One from before tokens is asked
    /// once: what's at its path later could be anybody's.
    fn try_again(&self, id: u64) {
        let host = {
            let mut entries = self.entries();
            if !entries.open {
                return;
            }
            let Some(entry) = entries.at(id) else {
                return;
            };
            let (Some(host), State::Uncertain { trying: false }, false) =
                (&entry.host, &entry.state, entry.aside)
            else {
                return;
            };
            let host = host.clone();
            entry.state = State::Uncertain { trying: true };
            host
        };
        let entries = Arc::downgrade(&self.0);
        let trying = move || {
            while looked_for(&entries, id, &host) {
                if let Ok(held) = connect(&host) {
                    if let Some(entries) = entries.upgrade() {
                        Self(entries).answered(id, held);
                    }
                    return;
                }
                if host.1.is_none() {
                    if let Some(entries) = entries.upgrade() {
                        Self(entries).uncertain(id);
                    }
                    return;
                }
                std::thread::sleep(AGAIN);
            }
        };
        if std::thread::Builder::new().spawn(trying).is_err()
            && let Some(entry) = self.entries().at(id)
        {
            entry.state = State::Uncertain { trying: false };
        }
    }

    /// The host of `id` answered on `held`: kept for the side pane, unless it's no longer looked
    /// for.
    fn answered(&self, id: u64, held: Held) {
        if let Some(entry) = self.entries().at(id)
            && matches!(entry.state, State::Starting | State::Uncertain { .. })
        {
            entry.state = State::Ready(held);
        }
        crate::wake::poke();
    }
}

fn public(entry: &Entry) -> String {
    match entry.lost {
        0 => format!("h{}", entry.id),
        times => format!("h{}.{times}", entry.id),
    }
}

fn may_start(gate: Gate) -> std::io::Result<()> {
    match gate {
        Gate::Open => Ok(()),
        Gate::Shut(_) => Err(std::io::Error::other(
            "the workspace is being stopped, so nothing was started: try again in a moment",
        )),
        Gate::Over => Err(std::io::Error::other(
            "the workspace is stopping, so nothing was started",
        )),
    }
}

/// Whether the program of `host` was heard to end, on any connection here, and its host has gone
/// too, as somebody else read what it had to say: nothing is left to join.
fn over_and_gone(host: &Host) -> bool {
    crate::last_words::ended(host)
        && std::fs::symlink_metadata(&host.0)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// Whether the entry `id` still waits for its host to answer: one that ended and went meanwhile
/// goes.
fn looked_for(entries: &Weak<Mutex<Entries>>, id: u64, host: &Host) -> bool {
    let Some(entries) = entries.upgrade() else {
        return false;
    };
    let ledger = Ledger(entries);
    let mut entries = ledger.entries();
    if over_and_gone(host) {
        entries.all.retain(|entry| entry.id != id);
        return false;
    }
    (entries.at(id))
        .is_some_and(|entry| !entry.aside && matches!(entry.state, State::Uncertain { .. }))
}

/// A connection to `host` itself, never to another at its path: one from before tokens says
/// nothing of itself, so its notes must have no token before and after, or one that took its
/// place since would be had as it (codex-review on #347's ledger, 3).
fn connect((socket, token): &Host) -> std::io::Result<Held> {
    if let Some(token) = token {
        return Held::connect_as(socket, Some(token));
    }
    let unnamed = || match crate::hold::token_of(socket)? {
        None => Ok(()),
        Some(_) => Err(std::io::Error::other("another host took its place")),
    };
    unnamed()?;
    let held = Held::connect(socket)?;
    unnamed()?;
    if held.id().is_some() {
        return Err(std::io::Error::other("another host took its place"));
    }
    Ok(held)
}

/// One launch, from before it begins. Let go with nothing said of how it went, it's kept as one
/// that may run where its name was already taken.
pub(crate) struct Launch {
    ledger: Ledger,
    id: u64,
    over: bool,
}

impl Launch {
    /// It's spawned right after this: `token` is what its host will say. One step with the look
    /// at whether a stop was decided meanwhile (`Ledger::commit`): if so it's refused, and nothing
    /// of it runs; if not, whoever decides one from here on finds it.
    pub(crate) fn spawns(&self, socket: &Path, token: &str) -> std::io::Result<()> {
        #[cfg(test)]
        happens(&BEFORE_SPAWN);
        let mut entries = self.ledger.entries();
        if entries.gate == Gate::Over {
            return may_start(Gate::Over);
        }
        if let Some(entry) = entries.at(self.id) {
            entry.host = Some((socket.to_path_buf(), Some(token.to_string())));
        }
        Ok(())
    }

    /// It answered whoever started it. An open workspace's own connection is made here, off its
    /// loop; one that opens later makes its own then.
    pub(crate) fn answers(mut self) {
        self.over = true;
        let host = {
            let mut entries = self.ledger.entries();
            let open = entries.open;
            (entries.at(self.id))
                .and_then(|entry| entry.host.clone())
                .filter(|_| open)
        };
        match host.map(|host| connect(&host)) {
            Some(Ok(held)) => self.ledger.answered(self.id, held),
            _ => self.ledger.uncertain(self.id),
        }
    }

    /// The workspace started it itself, and its tab is there: not a moment before, or a stop
    /// between the two names nobody (codex-review on #347's ledger, 4).
    pub(crate) fn held(mut self) {
        self.over = true;
        self.ledger.joined(self.id);
    }

    /// It failed with `error`: only one that shows nothing ran, nor can, ends the entry.
    pub(crate) fn failed(mut self, error: &std::io::Error) {
        self.over = true;
        if crate::hold::launched(error) {
            self.ledger.uncertain(self.id);
        } else {
            self.forget();
        }
    }

    fn forget(&self) {
        (self.ledger.entries().all).retain(|entry| entry.id != self.id);
    }
}

impl Drop for Launch {
    fn drop(&mut self) {
        if self.over {
            return;
        }
        let known = (self.ledger.entries().at(self.id)).is_some_and(|entry| entry.host.is_some());
        if known {
            self.ledger.uncertain(self.id);
        } else {
            self.forget();
        }
    }
}

/// What a test has happen at a moment, once.
#[cfg(test)]
type Then = std::cell::RefCell<Option<Box<dyn FnOnce()>>>;

#[cfg(test)]
thread_local! {
    /// Runs once, as soon as this thread has looked at a ledger and let go of it: what another
    /// thread may do between two looks.
    pub(crate) static AFTER_LOOK: Then = const { std::cell::RefCell::new(None) };
    /// Runs once, as this thread is about to decide a stop.
    pub(crate) static BEFORE_COMMIT: Then = const { std::cell::RefCell::new(None) };
    /// Runs once, as this thread is about to spawn a launch.
    pub(crate) static BEFORE_SPAWN: Then = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn happens(moment: &'static std::thread::LocalKey<Then>) {
    let then = moment.with(|then| then.borrow_mut().take());
    if let Some(then) = then {
        then();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// Stands in for a host at `socket` that says `token` once `speaks`, and keeps every
    /// connection until it's dropped.
    struct StandIn {
        over: Arc<AtomicBool>,
        /// How many it let in, and how many of them wait for its word now, still connected.
        came: Arc<AtomicUsize>,
        waits: Arc<AtomicUsize>,
    }

    impl StandIn {
        fn at(socket: &Path, token: &str, speaks: Arc<AtomicBool>) -> Self {
            let listener = UnixListener::bind(socket).unwrap();
            listener.set_nonblocking(true).unwrap();
            let (over, token) = (Arc::new(AtomicBool::new(false)), token.to_string());
            let ends = over.clone();
            let (came, waits) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
            let (counts, waiting_now) = (came.clone(), waits.clone());
            std::thread::spawn(move || {
                let mut waiting: Vec<std::os::unix::net::UnixStream> = Vec::new();
                let mut kept = Vec::new();
                while !ends.load(Ordering::SeqCst) {
                    if let Ok((stream, _)) = listener.accept() {
                        stream.set_nonblocking(true).unwrap();
                        counts.fetch_add(1, Ordering::SeqCst);
                        waiting.push(stream);
                    }
                    // Nobody says a thing before it does: one that reads as over has gone.
                    waiting.retain_mut(|stream| {
                        !matches!(std::io::Read::read(stream, &mut [0]), Ok(0))
                    });
                    waiting_now.store(waiting.len(), Ordering::SeqCst);
                    if speaks.load(Ordering::SeqCst) {
                        for mut stream in waiting.drain(..) {
                            let mut said = vec![b'n'];
                            said.extend((token.len() as u32).to_be_bytes());
                            said.extend(token.as_bytes());
                            let _ = stream.write_all(&said);
                            kept.push(stream);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            });
            Self { over, came, waits }
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            self.over.store(true, Ordering::SeqCst);
        }
    }

    fn speaks(now: bool) -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(now))
    }

    #[track_caller]
    fn taken_by_and_by(ledger: &Ledger) -> Ready {
        let start = Instant::now();
        loop {
            let mut taken = ledger.take();
            assert!(taken.len() < 2, "more than one answered");
            if let Some(ready) = taken.pop() {
                return ready;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "never answered");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn tab(host: &Host, exited: bool, ended: bool) -> Tab {
        Tab {
            name: "helper".into(),
            host: host.clone(),
            exited,
            ended,
        }
    }

    /// A start that shows nothing ran leaves nothing; one whose program may run stays, also
    /// where whoever started it went without a word, and is taken once it answers, by one alone.
    #[test]
    fn a_failed_start_that_may_have_run_stays_until_it_answers() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        ledger.enter(&[], false);
        ledger
            .begin("helper")
            .unwrap()
            .failed(&std::io::Error::other("no"));
        drop(ledger.begin("helper").unwrap());
        assert!(ledger.is_empty(), "nothing ran");
        for (at, dropped) in [false, true].into_iter().enumerate() {
            let socket = dir.path().join(format!("{at}.sock"));
            let launch = ledger.begin("helper").unwrap();
            launch.spawns(&socket, "token").unwrap();
            assert!(ledger.unsettled());
            if dropped {
                drop(launch);
            } else {
                launch.failed(&crate::hold::launched_for_test("may run"));
            }
            assert!(ledger.unsettled() && ledger.take().is_empty());
            let _host = StandIn::at(&socket, "token", speaks(true));
            let ready = taken_by_and_by(&ledger);
            assert_eq!(ready.host, (socket, Some("token".into())));
            assert!(ledger.take().is_empty(), "taken twice");
            assert!(ledger.unsettled(), "taken isn't shown yet");
            ledger.joined(ready.id);
            assert!(!ledger.unsettled());
            ledger.settle(&[tab(&ready.host, true, true)], &[], &[]);
            assert!(ledger.is_empty(), "its end is proven");
        }
    }

    /// Silent hosts hold up a workspace that opens for one wait, all together, never one each: all
    /// are asked before any has answered. What answers is there at once, and what answers later is
    /// taken then, each of them.
    #[test]
    fn silent_hosts_hold_up_an_open_once_all_together() {
        let dir = tempfile::tempdir().unwrap();
        let later = speaks(false);
        let mut hosts = Vec::new();
        let mut found = Vec::new();
        for at in 0..4 {
            let socket = dir.path().join(format!("{at}.sock"));
            std::fs::write(socket.with_extension("json"), r#"{"id":"token"}"#).unwrap();
            let when = if at == 0 { speaks(true) } else { later.clone() };
            hosts.push(StandIn::at(&socket, "token", when));
            found.push((format!("helper-{at}"), socket));
        }
        let ledger = Ledger::default();
        let within = Duration::from_millis(700);
        let began = Instant::now();
        ledger.scan(&found, within);
        assert!(began.elapsed() >= within, "SET-UP: none was silent");
        let ready = ledger.take();
        assert_eq!(ready.len(), 1);
        assert!(ready[0].name == "helper-0" && ready[0].before);
        // All three wait at one moment, on connections still open: asked in turn, the second
        // would be only once the first was given up.
        let began = Instant::now();
        while (hosts[1..].iter()).any(|host| host.waits.load(Ordering::SeqCst) == 0) {
            assert!(began.elapsed() < Duration::from_secs(20), "asked in turn");
            std::thread::sleep(Duration::from_millis(2));
        }
        later.store(true, Ordering::SeqCst);
        let mut names = Vec::new();
        while names.len() < 3 {
            names.extend(ledger.take().into_iter().map(|ready| ready.name));
            assert!(began.elapsed() < Duration::from_secs(40), "only {names:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        names.sort();
        assert_eq!(names, ["helper-1", "helper-2", "helper-3"]);
    }

    /// Before a workspace opens no connection is made: nobody would read it, and its host would
    /// hold the agent back for it. One that opens has the agent all the same, as one that ran
    /// before.
    #[test]
    fn nothing_connects_before_a_workspace_is_there_to_read() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        let socket = dir.path().join("lead.sock");
        std::fs::write(socket.with_extension("json"), r#"{"id":"token"}"#).unwrap();
        let host = StandIn::at(&socket, "token", speaks(true));
        let launch = ledger.begin("lead").unwrap();
        launch.spawns(&socket, "token").unwrap();
        launch.answers();
        std::thread::sleep(Duration::from_millis(300));
        assert!(ledger.take().is_empty() && ledger.unsettled());
        assert_eq!(host.came.load(Ordering::SeqCst), 0, "it was connected to");
        ledger.scan(&[("lead".into(), socket)], Duration::from_secs(20));
        let ready = taken_by_and_by(&ledger);
        assert!(ready.name == "lead" && ready.before);
        assert_eq!(host.came.load(Ordering::SeqCst), 1);
    }

    /// One from before tokens whose place another took while it waited to be asked is forgotten,
    /// and the other is had once, as itself (codex-review on #347's ledger, 3).
    #[test]
    fn a_host_that_took_an_unnamed_ones_place_is_never_had_as_it() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        ledger.enter(&[], false);
        let socket = dir.path().join("old.sock");
        std::fs::write(socket.with_extension("json"), "{}").unwrap();
        assert_eq!(crate::hold::token_of(&socket).unwrap(), None, "SET-UP");
        let waiting = State::Uncertain { trying: false };
        let old = ledger
            .entries()
            .add("old", Some((socket.clone(), None)), waiting, true);
        std::fs::write(socket.with_extension("json"), r#"{"id":"token"}"#).unwrap();
        let _other = StandIn::at(&socket, "token", speaks(true));
        ledger.try_again(old);
        let began = Instant::now();
        while !ledger.is_empty() {
            assert!(ledger.take().is_empty(), "the other was had as it");
            assert!(began.elapsed() < Duration::from_secs(20), "still tried");
            std::thread::sleep(Duration::from_millis(5));
        }
        let found = [("other".to_string(), socket.clone())];
        ledger.enter(&found, false);
        let ready = taken_by_and_by(&ledger);
        assert_ne!(ready.id, old);
        assert_eq!(ready.host, (socket, Some("token".into())));
        assert_eq!(ready.held.id(), Some("token"));
        ledger.joined(ready.id);
        ledger.enter(&found, false);
        std::thread::sleep(Duration::from_millis(200));
        assert!(ledger.take().is_empty(), "had twice");
    }

    /// One whose connection went without its end said is looked for again; one closed on purpose
    /// never is, and stays until its end is proven.
    #[test]
    fn a_lost_connection_is_tried_again_and_a_closed_tab_isnt() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        for (at, on_purpose) in [false, true].into_iter().enumerate() {
            let host = (dir.path().join(format!("{at}.sock")), Some("t".to_string()));
            let _stands = StandIn::at(&host.0, "t", speaks(true));
            ledger.settle(&[tab(&host, false, false)], &[], &[]);
            assert!(!ledger.unsettled() && !ledger.is_empty());
            if on_purpose {
                ledger.settle(&[], std::slice::from_ref(&host), &[]);
                std::thread::sleep(Duration::from_millis(300));
                assert!(ledger.take().is_empty(), "joined again");
                assert!(ledger.unsettled(), "its end isn't proven");
            } else {
                ledger.settle(&[tab(&host, true, false)], &[], &[]);
                let ready = taken_by_and_by(&ledger);
                assert_eq!(ready.host, host);
                ledger.joined(ready.id);
            }
            ledger.settle(&[tab(&host, true, true)], &[], &[]);
            assert!(ledger.is_empty());
        }
    }

    /// One whose host is gone, with that very launch's record put aside, keeps no server alive,
    /// and is known all the same. Not while its host's lock or socket is there, as where it's
    /// only silent; nor by another launch's record, or one marked as what may still run
    /// (claude-1's ruling on #347).
    #[test]
    fn a_killed_hosts_agent_put_aside_keeps_no_server_but_is_still_known() {
        use std::os::unix::fs::PermissionsExt;
        for (case, record, beside, settles) in [
            ("gone", "t", None, true),
            ("its lock is there", "t", Some("held.lock"), false),
            ("its socket is there", "t", Some("held.sock"), false),
            ("another's record", "other", None, false),
            ("may still run", "t", Some("stopped/held.unsure"), false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let aside = dir.path().join("stopped");
            std::fs::create_dir(&aside).unwrap();
            std::fs::set_permissions(&aside, std::fs::Permissions::from_mode(0o700)).unwrap();
            let ledger = Ledger::default();
            let host = (dir.path().join("held.sock"), Some("t".to_string()));
            // With no workspace ever open, as the broker started it.
            let launch = ledger.begin("lead").unwrap();
            launch.spawns(&host.0, "t").unwrap();
            launch.answers();
            assert!(ledger.unsettled(), "{case}: nothing is known of it yet");
            if let Some(beside) = beside {
                std::fs::write(dir.path().join(beside), "").unwrap();
            }
            let notes = format!(r#"{{"id":"{record}"}}"#);
            std::fs::write(aside.join("held.json"), notes).unwrap();
            std::thread::sleep(LOOK + Duration::from_millis(50));
            assert_eq!(!ledger.unsettled(), settles, "{case}");
            let named = ledger.left();
            assert_eq!(
                named.len(),
                1,
                "{case}: no stop names it, with no end proven"
            );
            assert!(
                named[0].name == "lead" && named[0].aside == settles,
                "{case}"
            );
        }
    }

    /// A stop and a start let in before it are decided in one step, whichever comes first: the
    /// stop first, and nothing is spawned; the start first, and the stop finds it, by the name and
    /// the id it had before it ran (#347's gate).
    #[test]
    fn a_start_let_in_before_a_stop_is_named_by_it_or_never_spawned() {
        let socket = PathBuf::from("/nowhere/lead.sock");
        for stop_first in [true, false] {
            let ledger = Ledger::default();
            let launch = ledger.begin("lead").unwrap();
            let listed = ledger.left();
            assert_eq!(listed.len(), 1);
            assert!(listed[0].name == "lead" && listed[0].starting);
            assert!(ledger.shut(1));
            assert!(ledger.begin("late").is_err(), "one began as a stop decided");
            if !stop_first {
                launch.spawns(&socket, "token").unwrap();
                let host = (socket.clone(), Some("token".to_string()));
                assert_eq!(ledger.public(&host).as_ref(), Some(&listed[0].id));
            }
            let ids = |left: &[Left]| left.iter().map(|l| l.id.clone()).collect::<Vec<_>>();
            assert!(ledger.commit(1, |left| left.is_empty()).is_err());
            let decided = ledger.commit(1, |left| ids(left) == ids(&listed)).unwrap();
            assert_eq!(ids(&decided), ids(&listed));
            if stop_first {
                let refused = launch.spawns(&socket, "token").unwrap_err();
                launch.failed(&refused);
                assert!(ledger.is_empty(), "one that never ran is still named");
            }
            ledger.open(1);
            assert!(
                ledger.begin("late").is_err(),
                "it opened after a stop was decided"
            );
        }
    }

    /// Only the stop that shut the gate opens it or decides by it; let go, launches begin again.
    #[test]
    fn one_stop_never_opens_or_uses_anothers_gate() {
        let ledger = Ledger::default();
        assert!(ledger.shut(1) && ledger.shut(1));
        assert!(!ledger.shut(2), "two decided at once");
        ledger.open(2);
        assert!(ledger.may_begin().is_err(), "the second opened the first's");
        assert_eq!(ledger.commit(2, |_| true), Err(Undecided::Changed));
        ledger.open(1);
        assert!(ledger.may_begin().is_ok());
        assert_eq!(
            ledger.commit(1, |_| true),
            Err(Undecided::Changed),
            "decided once let go"
        );
        assert!(ledger.shut(2));
        assert_eq!(ledger.commit(2, |_| true), Ok(Vec::new()));
        assert!(!ledger.shut(3));
    }
}
