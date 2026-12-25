//! What this process last says to its agents' hosts: to stop, or that a program was seen to end.
//!
//! All that's sent to a host is queued and written by a thread (`outbox`). As a server ended,
//! what was only queued went with it: an agent told to stop ran on with no server, and a host
//! whose program had ended waited for someone to see it (#347). So each such word is kept here
//! until it's known what became of it, and an ending server waits for its own (`finish`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::outbox::{Fate, Outbox};

/// Who a word is for, and all that's told of it later: known as it's said, as the tab it was
/// closed with may be gone by then, and its notes put aside.
#[derive(Clone)]
pub struct To {
    pub socket: PathBuf,
    /// The token its start made for it: another host at the same path has another.
    pub id: Option<String>,
    /// Set once the host said on this connection that its program ended.
    pub ended: Arc<AtomicBool>,
    /// Set once the host said it takes its own quit's mark away.
    pub settles: Arc<AtomicBool>,
    /// What a quit's mark calls its launch.
    pub launch: String,
}

/// Which host a connection is to: known by its path and token, whichever connection it is. One
/// from before tokens can't be told from another at its path later, so there it's the
/// connection itself (codex-review on #347).
type Host = (PathBuf, Option<String>, usize);

impl To {
    fn host(&self) -> Host {
        let connection = match self.id {
            Some(_) => 0,
            None => Arc::as_ptr(&self.ended) as usize,
        };
        (self.socket.clone(), self.id.clone(), connection)
    }

    /// Whether its program is known to have ended: said on this connection, or on any to the
    /// same host.
    fn over(&self, over: &BTreeSet<Host>) -> bool {
        self.ended.load(Ordering::SeqCst) || over.contains(&self.host())
    }
}

/// What an agent is called where nobody said its name.
const NAMELESS: &str = "An agent";

struct Word {
    to: To,
    /// Whether it's the word to stop; else that its end was seen.
    stop: bool,
    /// The agent's name, where who told it to stop knew.
    name: Option<String>,
    fate: Fate,
}

/// What this process said to its hosts, whichever workspace's they are: a closed tab takes its
/// queue along.
struct Said {
    words: Vec<Word>,
    /// The hosts heard to say their program ended, on any connection: those with tokens alone,
    /// as another's connection may stand where one was.
    over: BTreeSet<Host>,
    /// Those a word to stop is known to have reached, once that word itself is let go
    /// (`compact`): one said again that fails is no news. With tokens alone, too.
    reached: BTreeSet<Host>,
    /// The hosts whose agents' records a quit kept, marked as what may still run
    /// (`hold::keep_to_quit`).
    kept: Vec<To>,
    /// The hosts something is still read from, each by how many connections (`reads`).
    reading: BTreeMap<Host, usize>,
}

static SAID: Mutex<Said> = Mutex::new(Said {
    words: Vec::new(),
    over: BTreeSet::new(),
    reached: BTreeSet::new(),
    kept: Vec::new(),
    reading: BTreeMap::new(),
});

impl Said {
    /// Lets go of the words nothing more is to be told of, keeping only which hosts they
    /// reached: also where nobody ever waits for them, as outside a server.
    fn compact(&mut self) {
        for word in &self.words {
            let host = word.to.host();
            if word.stop
                && word.to.id.is_some()
                && word.fate.get() == Some(&true)
                && !self.over.contains(&host)
            {
                self.reached.insert(host);
            }
        }
        let (over, reached) = (&self.over, &self.reached);
        self.words.retain(|word| {
            let Some(written) = word.fate.get().copied() else {
                return true;
            };
            // One from before tokens, that its connection can say nothing more to.
            let alone = word.to.id.is_none() && Arc::strong_count(&word.to.ended) == 1;
            word.stop
                && !word.to.over(over)
                && !reached.contains(&word.to.host())
                && !(alone && written)
        });
    }
}

/// Whether the program of the host at that socket, with that token, was heard to end, on any
/// connection here. Never known of one from before tokens.
pub(crate) fn ended((socket, id): &(PathBuf, Option<String>)) -> bool {
    let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    id.is_some() && (said.over.iter()).any(|(at, whose, _)| at == socket && whose == id)
}

/// What the host `to` says is read, until this is dropped: once all of it was, or nobody takes it.
pub struct Reading(Host);

/// The host `to` is read from now on: until that's over it may still say that its program ended,
/// which an end waits for where the word to stop never arrived. A host that goes says so first,
/// and on a busy machine it's read late: given a tenth of a second for it, an agent that had
/// ended was named as what may still run.
pub fn reads(to: &To) -> Reading {
    let host = to.host();
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    *said.reading.entry(host.clone()).or_default() += 1;
    Reading(host)
}

impl Drop for Reading {
    fn drop(&mut self) {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(connections) = said.reading.get_mut(&self.0) {
            *connections -= 1;
            if *connections == 0 {
                said.reading.remove(&self.0);
            }
        }
    }
}

/// A quit kept the record of the agent of the host `to`, which it tells to stop: `finish` sees
/// to its mark.
pub fn kept(to: To) {
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    said.kept.push(to);
}

/// Tells the host `to` to stop its agent, called `name` where that's known, by `word`.
pub fn stop(out: &Outbox, to: To, name: Option<&str>, word: &[u8]) {
    say(out, to, true, name, word);
}

/// Tells the host `to` that its program was heard to end, by `word`, and has that known here.
pub fn seen(out: &Outbox, to: To, word: &[u8]) {
    say(out, to, false, None, word);
}

fn say(out: &Outbox, to: To, stop: bool, name: Option<&str>, word: &[u8]) {
    let fate = Fate::default();
    {
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !stop {
            // Known together with the word that answers it, so an end that looks between the
            // two finds neither or both (codex-review on #347).
            to.ended.store(true, Ordering::SeqCst);
            if to.id.is_some() {
                // For every word to that host, said on another connection too.
                said.reached.remove(&to.host());
                said.over.insert(to.host());
            }
        }
        said.compact();
        // Before it's queued, so an end that begins meanwhile finds it.
        said.words.push(Word {
            to,
            stop,
            name: name.map(str::to_string),
            fate: fate.clone(),
        });
    }
    out.follow(word, fate);
}

/// Waits up to `within`, for all together, until it's known of each word to a host in `folder`
/// whether it was written, and, where one to stop wasn't, until all its host said is read
/// (`reads`). Gives the agents no word to stop reached, by name and with the token
/// of their launch where it has one, and forgets the folder's words: a later end tells only of
/// its own.
///
/// Of the agents whose records a quit kept, one told by a host from before `SETTLES` is waited
/// for until its end is heard, in the same time, as nobody else would take its mark away. The
/// next open tells one not heard to end again (`hold::stop_again`); one from before tokens
/// can't be told from another then, and has its notes beside its socket again, to be joined by.
pub fn finish(folder: &Path, within: Duration) -> Vec<(String, Option<String>)> {
    finish_by(folder, within, || {})
}

/// `finish`, calling `looked` once it has seen, each time, what became of each word.
fn finish_by(folder: &Path, within: Duration, looked: impl Fn()) -> Vec<(String, Option<String>)> {
    let began = Instant::now();
    let ours = |to: &To| to.socket.parent() == Some(folder);
    loop {
        {
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            let Said {
                words,
                over,
                reached,
                kept,
                reading,
            } = &mut *said;
            // Seen once each time, for all that's decided on it, as the thread that writes it
            // takes no lock of this: seen again, one written meanwhile was neither waited for
            // nor known to have arrived, and its agent was named (codex-review on #347).
            let seen: Vec<_> = (words.iter())
                .filter(|word| ours(&word.to))
                .map(|word| (word, word.fate.get().copied(), word.to.over(over)))
                .collect();
            looked();
            // One told once was told, whatever became of another word to it.
            let mut told: BTreeSet<Host> = (seen.iter())
                .filter(|(word, fate, _)| word.stop && *fate == Some(true))
                .map(|(word, ..)| word.to.host())
                .collect();
            told.extend(reached.iter().cloned());
            let settled =
                |word: &Word, over: bool| word.stop && (over || told.contains(&word.to.host()));
            let waits = seen.iter().any(|(word, fate, over)| match fate {
                None => !settled(word, *over),
                Some(true) => false,
                // Its end may still be read, on any connection to it.
                Some(false) => {
                    word.stop && !settled(word, *over) && reading.contains_key(&word.to.host())
                }
            });
            let waits = waits
                || (kept.iter().filter(|to| ours(to))).any(|to| {
                    told.contains(&to.host())
                        && !to.over(over)
                        && !to.settles.load(Ordering::SeqCst)
                });
            if !waits || began.elapsed() >= within {
                let mut left: BTreeMap<Host, Option<String>> = BTreeMap::new();
                for (word, _, over) in &seen {
                    if word.stop && !settled(word, *over) {
                        let name = left.entry(word.to.host()).or_default();
                        // One said without a name never takes the place of a name.
                        if word.name.is_some() {
                            name.clone_from(&word.name);
                        }
                    }
                }
                let (quit, others): (Vec<To>, Vec<To>) = kept.drain(..).partition(ours);
                *kept = others;
                let quit: Vec<_> = (quit.into_iter()).map(|to| (to.over(over), to)).collect();
                words.retain(|word| !ours(&word.to));
                for hosts in [over, reached] {
                    hosts.retain(|(socket, ..)| socket.parent() != Some(folder));
                }
                drop(said);
                for (over, to) in quit {
                    if over {
                        crate::hold::seen_ended(&to.socket, &to.launch);
                    } else if to.id.is_none() {
                        crate::hold::keep_unsure(&to.socket);
                    }
                }
                let mut left: Vec<_> = (left.into_iter())
                    .map(|((_, id, _), name)| (name.unwrap_or_else(|| NAMELESS.to_string()), id))
                    .collect();
                left.sort();
                return left;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Write};
    use std::sync::mpsc::{Receiver, Sender, channel};

    const SHORT: Duration = Duration::from_millis(50);
    const LONG: Duration = Duration::from_secs(30);
    /// How late a busy machine may read what a host said.
    const LATE: Duration = Duration::from_millis(300);

    /// `finish_by`, giving only the names.
    fn finish_by(folder: &Path, within: Duration, looked: impl Fn()) -> Vec<String> {
        let left = super::finish_by(folder, within, looked);
        left.into_iter().map(|(name, _)| name).collect()
    }

    fn finish(folder: &Path, within: Duration) -> Vec<String> {
        finish_by(folder, within, || {})
    }

    /// What became of the last word to a host in `folder`, once that's known. For what's called
    /// as an end looks, which holds the lock the words are under.
    fn last_fate(folder: &Path) -> Fate {
        let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        let mut words = said.words.iter().rev();
        let last = words.find(|word| word.to.socket.parent() == Some(folder));
        last.unwrap().fate.clone()
    }

    #[track_caller]
    fn known(fate: &Fate) -> bool {
        let start = Instant::now();
        while fate.get().is_none() {
            // Said rather than waited for: every other test's words wait on this lock.
            assert!(start.elapsed() < Duration::from_secs(10), "never written");
            std::thread::sleep(Duration::from_millis(1));
        }
        fate.get() == Some(&true)
    }

    /// Takes so many writes, then fails each, or holds each until it's let go.
    struct Until {
        takes: usize,
        then: Option<Receiver<()>>,
        /// Whether what it held then fails.
        fails: bool,
    }

    impl Write for Until {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.takes > 0 {
                self.takes -= 1;
            } else if let Some(held) = &self.then {
                let _ = held.recv();
                if self.fails {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
            } else {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn fails_after(takes: usize) -> Outbox {
        let (then, fails) = (None, true);
        Outbox::new(Box::new(Until { takes, then, fails }))
    }

    /// Held from the write after `takes`, until what comes with it is dropped.
    fn held_after(takes: usize) -> (Outbox, Sender<()>) {
        holds(takes, false)
    }

    /// Held at once, until what comes with it is dropped, and then fails.
    fn fails_once_let_go() -> (Outbox, Sender<()>) {
        holds(0, true)
    }

    fn holds(takes: usize, fails: bool) -> (Outbox, Sender<()>) {
        let (go, held) = channel();
        let then = Some(held);
        (Outbox::new(Box::new(Until { takes, then, fails })), go)
    }

    /// `host`, of one from before tokens.
    fn tokenless(folder: &Path, name: &str) -> To {
        To {
            id: None,
            ..host(folder, name, "")
        }
    }

    fn host(folder: &Path, name: &str, id: &str) -> To {
        To {
            socket: folder.join(name),
            id: Some(id.into()),
            ended: Arc::default(),
            settles: Arc::default(),
            launch: id.into(),
        }
    }

    /// What's said of a word to stop is what became of that word: one whose own write failed,
    /// or one before it, or that its full queue refused, never arrived, though nothing waits
    /// any more; one that was written arrived, though what's behind it is stuck (codex-review
    /// on #347, 1).
    #[test]
    fn a_word_to_stop_is_judged_by_its_own_write() {
        let named = |case: &str, mut out: Outbox, full: bool| {
            let folder = Path::new("/nowhere").join(case);
            out.write_all(b"before").unwrap();
            if full {
                out.write_all(&vec![0; crate::outbox::MOST - 6]).unwrap();
            }
            stop(&out, host(&folder, "its.sock", "a"), Some(case), b"k");
            let _ = out.write_all(b"behind");
            let began = Instant::now();
            let left = finish(&folder, LONG);
            assert!(began.elapsed() < LONG, "{case}: waited for what's behind");
            left == [case]
        };
        assert!(named("fails-on-it", fails_after(1), false), "not said");
        assert!(named("fails-before-it", fails_after(0), false), "not said");
        let (out, _go) = held_after(0);
        assert!(named("refused", out, true), "not said");
        let (out, _go) = held_after(2);
        assert!(!named("stalls-behind-it", out, false), "it arrived");
    }

    /// A folder's words are waited for, its own alone, for so long at most, also once the
    /// queue they went into is dropped; those that never arrived are told once.
    #[test]
    fn an_end_waits_for_its_own_folders_words_and_tells_of_them_once() {
        let (folder, other) = (Path::new("/nowhere/own"), Path::new("/nowhere/other"));
        let tell = |folder: &Path, name: &str| {
            let (out, go) = held_after(0);
            stop(&out, host(folder, name, name), Some(name), b"k");
            go
        };
        let kept = [tell(folder, "two"), tell(folder, "one"), tell(other, "its")];
        let began = Instant::now();
        assert_eq!(finish(folder, SHORT), ["one", "two"]);
        assert!(began.elapsed() >= SHORT);
        assert!(finish(folder, LONG).is_empty(), "told twice");
        assert_eq!(finish(other, SHORT), ["its"], "another's was taken");
        drop(kept);
        // Written while it's waited for: nothing is left.
        let let_go = tell(folder, "one");
        let going = std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            drop(let_go);
        });
        let began = Instant::now();
        assert!(finish(folder, LONG).is_empty());
        assert!(began.elapsed() < LONG);
        going.join().unwrap();
    }

    /// A word written just as it's looked at, the first to its host or one said again after a
    /// full queue refused it, arrived: its agent isn't told of (codex-review on #347).
    #[test]
    fn a_word_written_as_its_looked_at_is_never_told_of_as_lost() {
        for (case, refused_first) in [("first", false), ("again", true)] {
            let folder = Path::new("/nowhere/between").join(case);
            let to = host(&folder, "its.sock", "a");
            if refused_first {
                let (mut full, _go) = held_after(0);
                full.write_all(&vec![0; crate::outbox::MOST]).unwrap();
                stop(&full, to.clone(), Some(case), b"k");
            }
            let (out, go) = held_after(0);
            stop(&out, to, Some(case), b"k");
            let (fate, go) = (last_fate(&folder), std::cell::Cell::new(Some(go)));
            let left = finish_by(&folder, LONG, || {
                drop(go.take());
                assert!(known(&fate));
            });
            assert!(left.is_empty(), "{case}: it arrived, and {left:?} is named");
        }
    }

    /// Refused by a full queue and written once that drained, it arrived; but not where the one
    /// told since is another host at the same path (codex-review on #347, 3).
    #[test]
    fn a_later_word_settles_an_earlier_one_to_the_same_host_alone() {
        for (case, id, left) in [("same", "a", vec![]), ("another", "b", vec!["first"])] {
            let folder = Path::new("/nowhere/later").join(case);
            let (mut out, go) = held_after(0);
            out.write_all(&vec![0; crate::outbox::MOST]).unwrap();
            stop(&out, host(&folder, "its.sock", "a"), Some("first"), b"k");
            drop(go);
            assert!(out.delivered(LONG));
            stop(&out, host(&folder, "its.sock", id), Some("second"), b"k");
            assert_eq!(finish(&folder, LONG), left, "{case}");
        }
    }

    /// A quit's record of a host that can't take its mark away itself is waited for until its
    /// end is heard; one whose host can keeps nobody waiting (#360).
    #[test]
    fn an_end_waits_for_an_agent_only_where_its_host_cant_settle_its_record() {
        let folder = Path::new("/nowhere/kept");
        let told = |name: &str| {
            let to = host(folder, name, name);
            stop(&fails_after(1), to.clone(), Some(name), b"k");
            kept(to.clone());
            to
        };
        told("able.sock").settles.store(true, Ordering::SeqCst);
        let began = Instant::now();
        assert!(finish(folder, LONG).is_empty());
        assert!(began.elapsed() < LONG, "waited for one that settles itself");
        told("silent.sock");
        let began = Instant::now();
        assert!(finish(folder, SHORT).is_empty(), "it was told");
        assert!(began.elapsed() >= SHORT, "not waited for");
        let to = told("ends.sock");
        let began = Instant::now();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            to.ended.store(true, Ordering::SeqCst);
        });
        assert!(finish(folder, LONG).is_empty());
        assert!((SHORT..LONG).contains(&began.elapsed()));
        ending.join().unwrap();
    }

    /// An agent whose end was heard isn't running, whatever became of the word to it, and isn't
    /// waited for; and that its end was seen is waited for, but tells of no agent.
    #[test]
    fn an_agent_seen_to_end_is_never_told_of_as_running() {
        let folder = Path::new("/nowhere/ended");
        let (out, _go) = held_after(0);
        let to = host(folder, "its.sock", "a");
        stop(&out, to.clone(), Some("ended"), b"k");
        to.ended.store(true, Ordering::SeqCst);
        let began = Instant::now();
        assert!(finish(folder, LONG).is_empty());
        assert!(began.elapsed() < LONG, "waited for one that ended");
        seen(&out, to, b"a");
        let began = Instant::now();
        assert!(finish(folder, SHORT).is_empty());
        assert!(began.elapsed() >= SHORT, "not waited for");
        // The word failed as its host went, whose last word is read long after.
        let to = host(folder, "gone.sock", "b");
        let reading = reads(&to);
        stop(&fails_after(0), to.clone(), Some("gone"), b"k");
        assert!(!known(&last_fate(folder)));
        let heard = std::thread::spawn(move || {
            std::thread::sleep(LATE);
            seen(&fails_after(1), to, b"a");
            drop(reading);
        });
        assert!(finish(folder, LONG).is_empty(), "its end was heard");
        heard.join().unwrap();
    }

    /// An end heard on any connection to a host is known for a word that failed on another, as
    /// where only the broker's watch heard it; not for another host's at that path, and of
    /// hosts from before tokens, which can't be told apart, only on the same connection
    /// (codex-review on #347, 2).
    #[test]
    fn an_end_heard_on_another_connection_settles_that_host_alone() {
        let folder = Path::new("/nowhere/heard");
        let with = |id: &str| host(folder, "its.sock", id);
        let old = tokenless(folder, "its.sock");
        for (case, told, heard, left) in [
            ("same", with("a"), with("a"), vec![]),
            ("another", with("a"), with("b"), vec!["another"]),
            (
                "old",
                tokenless(folder, "its.sock"),
                tokenless(folder, "its.sock"),
                vec!["old"],
            ),
            ("old, same", old.clone(), old, vec![]),
        ] {
            stop(&fails_after(0), told, Some(case), b"k");
            // Its answer is written, and forgotten as another word is said.
            let out = fails_after(1);
            seen(&out, heard, b"a");
            assert!(out.delivered(LONG), "{case}");
            stop(&fails_after(1), host(folder, "other.sock", "c"), None, b"k");
            assert_eq!(finish(folder, LONG), left, "{case}");
        }
    }

    /// One arrived word doesn't settle what failed to another host from before tokens at the
    /// same path.
    #[test]
    fn a_word_to_one_old_host_settles_none_to_another() {
        let folder = Path::new("/nowhere/old");
        stop(
            &fails_after(0),
            tokenless(folder, "its.sock"),
            Some("first"),
            b"k",
        );
        stop(
            &fails_after(1),
            tokenless(folder, "its.sock"),
            Some("second"),
            b"k",
        );
        assert_eq!(finish(folder, LONG), ["first"]);
    }

    /// What arrived, or whose end was heard, is let go as more is said, though nobody waits for
    /// it; but a word said again that fails is still known as one that had arrived.
    #[test]
    fn words_that_arrived_are_let_go_but_not_that_they_did() {
        let folder = Path::new("/nowhere/compact");
        let mine = || {
            let said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            let words = said.words.iter();
            words
                .filter(|w| w.to.socket.parent() == Some(folder))
                .count()
        };
        for n in 0..50 {
            let to = match n % 2 {
                0 => host(folder, &format!("{n}.sock"), "a"),
                _ => tokenless(folder, &format!("{n}.sock")),
            };
            let out = fails_after(1);
            stop(&out, to, Some("told"), b"k");
            assert!(out.delivered(LONG));
        }
        let again = || host(folder, "0.sock", "a");
        stop(&fails_after(0), again(), Some("told"), b"k");
        assert!(mine() <= 1, "{} are kept", mine());
        assert!(finish(folder, LONG).is_empty(), "it had arrived");
        // Its end heard, a failure before and after is let go too.
        stop(&fails_after(0), again(), Some("ended"), b"k");
        seen(&fails_after(0), again(), b"a");
        stop(&fails_after(0), again(), Some("ended"), b"k");
        assert!(finish(folder, LONG).is_empty(), "it was heard to end");
    }

    /// A word said with no name, as a move's, never takes the agent's name away.
    #[test]
    fn a_nameless_word_never_takes_an_agents_name_away() {
        let folder = Path::new("/nowhere/named");
        let to = || host(folder, "its.sock", "a");
        for names in [[Some("Codex"), None], [None, Some("Codex")]] {
            for name in names {
                stop(&fails_after(0), to(), name, b"k");
            }
            assert_eq!(finish(folder, LONG), ["Codex"]);
        }
        stop(&fails_after(0), to(), None, b"k");
        assert_eq!(finish(folder, LONG), [NAMELESS]);
    }

    /// After a word fails, however late, all its host still says is waited for, on any connection
    /// to it, and nothing else: read to its end with no word of one, the agent is named at once.
    /// Never past the one deadline (codex-review on #347, 3).
    #[test]
    fn a_failed_word_is_waited_on_while_its_host_is_still_read() {
        let folder = Path::new("/nowhere/late");
        let by = |id: &str| host(folder, "its.sock", id);
        let old = || tokenless(folder, "its.sock");
        let same = old();
        for (case, told, read, waited, ends) in [
            ("ends", by("a"), by("a"), true, true),
            ("ends unsaid", by("a"), by("a"), true, false),
            ("old, same connection", same.clone(), same, true, true),
            ("another's host", by("a"), by("b"), false, false),
            ("old, another connection", old(), old(), false, false),
        ] {
            let (out, go) = fails_once_let_go();
            stop(&out, told, Some(case), b"k");
            let reading = reads(&read);
            let began = Instant::now();
            // Where nothing it reads matters, it's read until after the end.
            let (over, done) = channel::<()>();
            let reader = std::thread::spawn(move || {
                drop(go);
                match waited {
                    true => std::thread::sleep(LATE),
                    false => {
                        let _ = done.recv();
                    }
                }
                if ends {
                    seen(&fails_after(1), read, b"a");
                }
                drop(reading);
            });
            let left = finish(folder, LONG);
            let took = began.elapsed();
            drop(over);
            reader.join().unwrap();
            let named: &[&str] = if ends { &[] } else { &[case] };
            assert_eq!(left, named, "{case}");
            assert!(took < LONG, "{case}: waited for what can't come");
            assert!(!waited || took >= LATE, "{case}: not waited for");
        }
        // Two connections to one host: one read to its end with no word of it, the other says it.
        let (first, other) = (by("two"), by("two"));
        let (reading, still) = (reads(&first), reads(&other));
        stop(&fails_after(0), first, Some("two"), b"k");
        drop(reading);
        assert!(!known(&last_fate(folder)));
        // Said only once an end has looked, with the word known to have failed.
        let (looks, looked) = channel::<()>();
        let reader = std::thread::spawn(move || {
            looked.recv().unwrap();
            seen(&fails_after(1), other, b"a");
            drop(still);
        });
        let left = finish_by(folder, LONG, || {
            let _ = looks.send(());
        });
        assert!(left.is_empty(), "the other still said it");
        reader.join().unwrap();
        // Read for good, as from a host that's stuck: the deadline stands.
        let to = by("a");
        let _reading = reads(&to);
        stop(&fails_after(0), to, Some("stuck"), b"k");
        let began = Instant::now();
        assert_eq!(finish(folder, SHORT), ["stuck"]);
        assert!((SHORT..LONG).contains(&began.elapsed()));
    }
}
