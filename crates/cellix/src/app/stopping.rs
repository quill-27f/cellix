//! Stopping notebook kernels: asked about first, waited for off the loop, and said to be done
//! only once the kernel is known to be gone (#322).

use std::sync::mpsc::TryRecvError;
use std::time::Instant;

use super::view::ViewId;
use super::*;
use crate::kernel::{ENDING, End, Stopped};
use cellix_wire::state::ObjectId;

/// How a stop's list names a notebook whose cells run.
pub(crate) const CELLS_IN: &str = "cells in ";

/// Where the person ends a program themselves, on the system Cellix runs on.
const TASKS: &str = if cfg!(target_os = "macos") {
    "Activity Monitor"
} else if cfg!(windows) {
    "Task Manager"
} else {
    "your system monitor"
};

/// A notebook's last kernel, which nobody saw end: its process's number, and the tab it was in.
/// A file opened by the same name later has no part in it.
pub(super) struct Unconfirmed {
    number: Option<u32>,
    tab: Option<u64>,
}

/// A kernel told to stop, whose end hasn't come yet.
pub(super) struct Stopping {
    pub file: PathBuf,
    /// Whose end it is, where its last word never comes.
    id: u64,
    /// The tab it was started from.
    tab: Option<u64>,
    /// What's said once it's gone, where its tab still stands.
    note: &'static str,
    stopped: std::sync::mpsc::Receiver<Stopped>,
}

/// The one check's word that a tab may go: nothing runs or stops for it, and no result of its
/// cells is only here unless the person said to leave it. Only `App::clear_to_close` gives one,
/// and only `App::take_tab`, which wants it, takes a tab out.
#[must_use]
pub(super) struct Cleared(ObjectId);

/// A tab's results that aren't in its file, by run, with the revision of its text: what a
/// question or a refusal named, and all that an answer to it can be about.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Left {
    tab: ObjectId,
    revision: u64,
    runs: Vec<usize>,
}

impl Left {
    /// Whether all that `editor` holds unsaved is what this names: its text as it was, and no
    /// result that came since.
    pub(super) fn covers(&self, editor: &Editor) -> bool {
        let waiting = (editor.notebook.as_ref()).map_or_else(Vec::new, |book| book.waiting());
        self.tab == editor.object
            && self.revision == editor.buffer.revision()
            && waiting.iter().all(|run| self.runs.contains(run))
    }
}

/// A kernel nobody saw end, till a window has shown the person so.
pub(super) struct Unsure {
    id: u64,
    file: PathBuf,
    number: Option<u32>,
    /// No other's: it says which notebook's, and which process or how many (`unsure_line`).
    words: String,
    /// It has stopped a close or quit, as one it's found on the way out does once.
    held: bool,
}

/// The person's Don't Save: whose window, for which way out, and over which results. It's good
/// for that one attempt.
pub(super) struct Agreed {
    pub view: ViewId,
    pub leaving: Leaving,
    pub results: Vec<Left>,
}

/// A close or quit that goes on once the kernels it told have ended.
pub(super) struct Going {
    leaving: Leaving,
    /// The window that asked, and the tab it closes.
    view: ViewId,
    tab: Option<ObjectId>,
    /// The "Stopping..." it waits under: with that gone, so is the wait.
    question: Option<ObjectId>,
}

fn name_of(file: &Path) -> String {
    file.file_name().map_or_else(
        || file.display().to_string(),
        |n| n.to_string_lossy().into(),
    )
}

/// The same where a window has no room for `App::unsure_line`: the process still says which. The
/// whole of it is in Notifications, and in the terminal once Cellix exits.
fn unsure_short(number: u32) -> String {
    format!("Kernel may still run (process {number})")
}

impl App {
    /// What's said where nobody saw the kernel of `file` go. No two are said alike, so a line on
    /// screen is about that one: a notebook whose name another has is said with its folder, and
    /// kernels of one notebook by their process, or counted where that isn't known.
    fn unsure_line(&self, file: &Path, number: Option<u32>) -> String {
        let tabs = self.editors.iter().filter_map(|e| e.buffer.path());
        let unsure = self.unsure.iter().map(|unsure| unsure.file.as_path());
        let known = self.unconfirmed.keys().map(PathBuf::as_path);
        let alike = |other: &Path| other != file && other.file_name() == file.file_name();
        let name = match tabs.chain(unsure).chain(known).any(alike) {
            true => self.relative(file),
            false => name_of(file),
        };
        match (number, self.unsure_ends.get(file)) {
            (Some(number), _) => format!(
                "Couldn't confirm that the kernel of {name} ended (process {number}): it may \
                 still run"
            ),
            (None, Some(count)) if *count > 1 => {
                format!("Couldn't confirm that {count} kernels of {name} ended: they may still run")
            }
            (None, _) => {
                format!("Couldn't confirm that the kernel of {name} ended: it may still run")
            }
        }
    }

    /// The short words for the first kernel `message` warns of, for a window without room for
    /// the message (`draw_status_row`).
    pub(super) fn unsure_in_short(&self, message: &str) -> Option<String> {
        let mut warned = self.unsure.iter().filter(|u| message.contains(&u.words));
        warned.find_map(|unsure| unsure.number).map(unsure_short)
    }

    /// Whether a notebook's tab still has something to wait for: cells that run or wait at the
    /// kernel, a kernel being stopped, whose last words are to come, or results that aren't in
    /// its file. Whatever closes tabs or lets a workspace go asks this.
    pub(super) fn notebook_busy(&self, editor: &Editor) -> bool {
        let Some(path) = editor.buffer.path() else {
            return false;
        };
        self.kernels
            .get(path)
            .is_some_and(|kernel| kernel.jobs() > 0)
            || self.stopping.iter().any(|kernel| kernel.file == path)
            || editor.notebook.as_ref().is_some_and(Notebook::unsaved)
    }

    /// The kernels whose cells `leaving` would stop, and which runs each has. Counted at the
    /// kernel: a page read again may have lost the cell that still runs.
    fn cells_stopped_by(&self, leaving: Leaving) -> Vec<(PathBuf, Vec<usize>)> {
        let only = match leaving {
            Leaving::CloseTab => match self.active_file() {
                Some(file) => Some(file),
                None => return Vec::new(),
            },
            Leaving::Quit => None,
        };
        let mut found: Vec<_> = (self.kernels.iter())
            .filter(|(file, kernel)| {
                kernel.jobs() > 0 && only.as_ref().is_none_or(|only| only == *file)
            })
            .map(|(file, kernel)| (file.clone(), kernel.runs().collect()))
            .collect();
        found.sort();
        found
    }

    /// Whether a kernel `leaving` waits for is still being stopped.
    fn stops_for(&self, leaving: Leaving, tab: Option<&Path>) -> bool {
        self.stopping
            .iter()
            .any(|kernel| leaving == Leaving::Quit || tab == Some(kernel.file.as_path()))
    }

    /// Whether a server must stay for its kernels: cells run or wait, or one is being stopped.
    /// An idle one doesn't keep it.
    pub(crate) fn cells_run(&self) -> bool {
        !self.stopping.is_empty() || self.kernels.values().any(|kernel| kernel.jobs() > 0)
    }

    /// The kernels whose cells run, by name and by identity: with the last run each was given,
    /// so a stop agreed to still stands as its cells go by, and lapses once more are sent.
    pub(crate) fn kernels_busy(&self) -> Vec<(String, String)> {
        self.kernels_where(
            |kernel| kernel.jobs() > 0,
            |name| format!("{CELLS_IN}{name}"),
        )
    }

    /// Those with nothing to run that have run a cell, whose variables go with them. Only what
    /// ends a server names them: closing and quitting don't ask about one.
    pub(crate) fn kernels_idle(&self) -> Vec<(String, String)> {
        self.kernels_where(
            |kernel| kernel.last > 0 && kernel.jobs() == 0,
            |name| format!("{name}'s idle kernel with its variables"),
        )
    }

    fn kernels_where(
        &self,
        which: impl Fn(&Kernel) -> bool,
        words: impl Fn(&str) -> String,
    ) -> Vec<(String, String)> {
        let mut found: Vec<_> = (self.kernels.iter())
            .filter(|(_, kernel)| which(kernel))
            .map(|(file, kernel)| (words(&name_of(file)), kernel))
            // Busy or idle is another thing to agree to, so it's another identity.
            .map(|(said, kernel)| {
                let state = if kernel.jobs() > 0 { 'k' } else { 'i' };
                (said, format!("{state}{}.{}", kernel.id, kernel.last))
            })
            .collect();
        found.sort();
        found
    }

    /// Whether a notebook's results couldn't be written into its file, and the person hasn't
    /// said to leave them: a window that lets the workspace go asks first. Those only waiting
    /// beside unsaved edits don't count, as they're kept with them.
    pub(super) fn results_refused(&self) -> bool {
        self.results_left().iter().any(|own| {
            let editor = self.editors.iter().find(|editor| editor.object == own.tab);
            editor.is_some_and(Editor::results_stuck) && !self.agreed_to(Leaving::Quit, own)
        })
    }

    /// Stops every kernel as the server itself ends, and saves what their cells had printed.
    /// Nothing is left to draw by then, so this is the one place that waits, for the one bound
    /// they share. Notes for the next open which nobody saw end, or are still stopping. Results
    /// that aren't in their files are for the caller to keep, and then to `note_results`.
    pub(crate) fn end_kernels(&mut self) {
        self.poll_kernels();
        let until = Instant::now() + ENDING;
        let files: Vec<PathBuf> = self.kernels.keys().cloned().collect();
        for file in files {
            self.tell_kernel(&file, until, "The kernel was stopped");
        }
        self.going = None;
        let last = until + std::time::Duration::from_secs(1);
        while !self.stopping.is_empty() && Instant::now() < last {
            self.poll_stopping();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        self.save_results();
        let unsure =
            (self.unconfirmed.iter()).map(|(file, last)| self.unsure_line(file, last.number));
        let late = self.stopping.iter().map(|kernel| {
            format!(
                "The cells in {} were still being stopped: their last output may be lost",
                name_of(&kernel.file)
            )
        });
        let said: Vec<String> = unsure.chain(late).collect();
        self.note_kernels(&said);
    }

    /// Every unsaved file as Don't Save's question showed it: a notebook with those of its
    /// results the question was `asked` over.
    pub(super) fn shown_unsaved(&self, asked: &[Left]) -> Vec<Left> {
        (self.unsaved_now().into_iter())
            .map(|(tab, revision)| {
                let own = asked.iter().find(|own| own.tab == tab);
                let runs = own.map_or_else(Vec::new, |own| own.runs.clone());
                Left {
                    tab,
                    revision,
                    runs,
                }
            })
            .collect()
    }

    /// Notes for the next open which notebooks' last results aren't in their files, and whether
    /// they're in the record of unsaved edits, whose last write was `kept`. Those the person
    /// agreed to lose aren't named.
    pub(crate) fn note_results(&mut self, kept: bool) {
        let left = self.results_left();
        let said: Vec<String> = (self.editors.iter())
            .filter(|editor| left.iter().any(|own| own.tab == editor.object))
            .filter(|editor| !self.thrown(editor))
            .map(|editor| {
                let whole = !editor.buffer.incomplete();
                let how = match kept && whole && self.writes_state() {
                    true => "they're kept with its unsaved edits",
                    false => "they couldn't be kept on disk",
                };
                let name = editor.title();
                format!("The last results in {name} aren't in its file: {how}")
            })
            .collect();
        self.note_kernels(&said);
    }

    /// The word already given for a quit, by Desktop's Stop or Stop and Quit, names the cells
    /// that run: they're stopped without another question. Says whether it did, or asked again.
    fn stops_as_agreed(&mut self) -> bool {
        if !self.stop_confirmed || self.keep_running || self.kernels_busy().is_empty() {
            return false;
        }
        match self.stop_check() {
            StopCheck::Lapsed(still) => self.ask_stop_again(still),
            StopCheck::Holds | StopCheck::NotAgreed => {
                // They're gone from what's left to stop because of this very yes.
                let busy: Vec<String> = self.kernels_busy().into_iter().map(|k| k.1).collect();
                if let Some(scope) = self.stop_scope.as_mut() {
                    scope.members.retain(|member| !busy.contains(member));
                }
                let runs: Vec<usize> = (self.cells_stopped_by(Leaving::Quit).into_iter())
                    .flat_map(|(_, runs)| runs)
                    .collect();
                self.stop_cells_and_leave(Leaving::Quit, &runs);
            }
        }
        true
    }

    /// Asks before `leaving` stops cells, or shows that they're being stopped, and says
    /// whether it did either: then nothing closes or quits yet.
    pub(super) fn asks_to_stop_cells(&mut self, leaving: Leaving) -> bool {
        // What was said already counts.
        self.poll_kernels();
        let stopped = self.cells_stopped_by(leaving);
        if stopped.is_empty() {
            let waits = self.stops_for(leaving, self.active_file().as_deref());
            if waits {
                self.wait_for_stop(leaving);
            }
            return waits;
        }
        if leaving == Leaving::Quit && self.stops_as_agreed() {
            return true;
        }
        let (leave, button) = match leaving {
            Leaving::CloseTab => ("close", "Stop and Close"),
            Leaving::Quit => ("quit", "Stop and Quit"),
        };
        let runs: Vec<usize> = stopped.iter().flat_map(|(_, runs)| runs).copied().collect();
        let place = match stopped.as_slice() {
            [(file, _)] => name_of(file),
            many => format!("{} notebooks", many.len()),
        };
        let title = match runs.len() {
            1 => format!("A cell is still running in {place}. Stop it and {leave}?"),
            // A kernel runs one at a time: any more of its own wait.
            cells if cells > stopped.len() => {
                format!("{cells} cells are running or waiting in {place}. Stop them and {leave}?")
            }
            cells => format!("{cells} cells are still running in {place}. Stop them and {leave}?"),
        };
        let each = match stopped.len() {
            1 => String::new(),
            _ => {
                let each = stopped
                    .iter()
                    .map(|(f, runs)| format!("{}: {}", name_of(f), runs.len()));
                format!("{}. ", each.collect::<Vec<_>>().join(", "))
            }
        };
        let mut buttons = vec![("Cancel", Choice::Cancel)];
        // The server runs on with them, and the window alone goes.
        let keeps = leaving == Leaving::Quit && self.view.steady;
        if keeps {
            buttons.push(("Keep Running", Choice::KeepRunning));
        }
        let what = match keeps {
            true => {
                "Stop keeps what's printed so far, and waiting cells don't run. Keep Running \
                 closes this window and the cells go on."
            }
            false => "What's printed so far is kept, and cells that wait don't run.",
        };
        buttons.push((button, Choice::StopCells(leaving, runs)));
        self.put_question(Confirm {
            title,
            detail: format!("{each}{what}"),
            buttons,
            selected: 0,
        });
        true
    }

    /// The yes to `asks_to_stop_cells`: all their kernels are told at once, with one bound. It
    /// was for the runs `agreed`. Some may be done by now, but with any other going, by
    /// whichever window, nothing is stopped and it's asked again.
    pub(super) fn stop_cells_and_leave(&mut self, leaving: Leaving, agreed: &[usize]) {
        self.poll_kernels();
        // One that went by itself as the question stood, and nobody saw end, isn't a cell done.
        let own = self.active_file().filter(|_| leaving == Leaving::CloseTab);
        if self.held_by_unsure(own.as_deref()) {
            return;
        }
        let stopped = self.cells_stopped_by(leaving);
        if (stopped.iter().flat_map(|(_, runs)| runs)).any(|run| !agreed.contains(run)) {
            self.asks_to_stop_cells(leaving);
            if let Some(raised) = self.raised.as_mut() {
                raised.reasked = true;
            }
            return;
        }
        let until = Instant::now() + ENDING;
        for (file, _) in stopped {
            self.tell_kernel(&file, until, "The kernel was stopped");
        }
        if self.stops_for(leaving, self.active_file().as_deref()) {
            self.wait_for_stop(leaving);
        } else {
            // They finished while the question stood.
            self.run_here(match leaving {
                Leaving::CloseTab => Command::CloseTab,
                Leaving::Quit => Command::Quit,
            });
        }
    }

    /// Tells the kernel of `file` to stop by `until`, waiting for nothing here.
    pub(super) fn tell_kernel(&mut self, file: &Path, until: Instant, note: &'static str) {
        if let Some(kernel) = self.kernels.remove(file) {
            self.stopping.push(Stopping {
                file: file.to_path_buf(),
                id: kernel.id,
                tab: kernel.tab,
                note,
                stopped: kernel.stop(until),
            });
        }
    }

    /// Stops the kernels whose notebook has no tab any more, as one just closed.
    pub(super) fn stop_closed_kernels(&mut self) {
        let closed: Vec<PathBuf> = (self.kernels.keys())
            .filter(|file| (self.editors.iter()).all(|e| e.buffer.path() != Some(file.as_path())))
            .cloned()
            .collect();
        for file in closed {
            self.tell_kernel(&file, Instant::now() + ENDING, "The kernel was stopped");
        }
    }

    fn wait_for_stop(&mut self, leaving: Leaving) {
        let tab = self.editors.get(self.active()).map(|e| e.object);
        let asked = self.put_question(Confirm {
            title: "Stopping...".to_string(),
            detail: match leaving {
                Leaving::CloseTab => {
                    "The cells are being stopped. The notebook closes once its kernel has ended."
                }
                Leaving::Quit => {
                    "The cells are being stopped. Cellix quits once their kernels have ended."
                }
            }
            .to_string(),
            // The cells stop all the same, so it doesn't say Cancel.
            buttons: vec![("Stay Open", Choice::Cancel)],
            selected: 0,
        });
        // Not asked, another question is up, and what that one goes on with stays its own.
        if asked {
            self.going = Some(Going {
                leaving,
                view: self.views.current,
                tab: tab.filter(|_| leaving == Leaving::CloseTab),
                question: self.raised.as_ref().map(|raised| raised.id),
            });
        }
    }

    /// Notes a kernel nobody saw end, and says so. Said isn't told: that takes a frame a window
    /// showed (`tell_unsure`), and until then it's for the next window, or the terminal as
    /// Cellix exits.
    /// `tab` is the one that started it: another notebook may have its name by now.
    pub(super) fn note_end_of(&mut self, file: &Path, tab: Option<u64>, ended: Option<(u64, End)>) {
        if let Some((id, End::Unsure(number))) = ended {
            crate::kernel::note(id, file, End::Unsure(number));
            self.unconfirmed
                .insert(file.to_path_buf(), Unconfirmed { number, tab });
            if number.is_none() {
                *self.unsure_ends.entry(file.to_path_buf()).or_default() += 1;
            }
            self.unsure.push(Unsure {
                id,
                file: file.to_path_buf(),
                number,
                words: String::new(),
                held: false,
            });
            // Another's name may be this one's: what's still to be told is said anew.
            let lines: Vec<String> = (self.unsure.iter())
                .map(|unsure| self.unsure_line(&unsure.file, unsure.number))
                .collect();
            for (unsure, words) in self.unsure.iter_mut().zip(lines) {
                unsure.words = words;
            }
            let words = self
                .unsure
                .last()
                .map(|u| u.words.clone())
                .unwrap_or_default();
            let detail = match number {
                Some(number) => format!(
                    "Process {number} wasn't seen to end. If it still runs, end it in {TASKS}"
                ),
                None => format!("It wasn't seen to end. If it still runs, end it in {TASKS}"),
            };
            let key = crate::kernel::row_key(id);
            let items = &self.inbox.items;
            self.kernel_rows
                .retain(|key, _| items.iter().any(|w| w.key == *key));
            self.kernel_rows
                .insert(key.clone(), (file.to_path_buf(), tab));
            self.inbox.note(crate::inbox::Waiting {
                kind: crate::inbox::Kind::Finished,
                key: key.clone(),
                title: format!("The kernel of {} may still run", self.relative(file)),
                detail,
                since: Instant::now(),
                target: crate::inbox::Target::Session(String::new()),
                occurrence: 0,
            });
            self.say(words);
        }
    }

    /// The tab `file` is open in.
    fn notebook_tab_id(&self, file: &Path) -> Option<u64> {
        let mut tabs = self.editors.iter();
        tabs.find(|e| e.buffer.path() == Some(file))
            .map(|e| e.object)
    }

    /// The end of a kernel of `file`'s tab, for a test that starts none.
    #[cfg(test)]
    pub(super) fn note_end(&mut self, file: &Path, ended: Option<(u64, End)>) {
        self.note_end_of(file, self.notebook_tab_id(file), ended);
    }

    /// The last kernel of `file`'s tab where nobody saw it end, and none has started since.
    pub(super) fn unconfirmed_here(&self, file: &Path) -> Option<&Unconfirmed> {
        let last = self.unconfirmed.get(file)?;
        (last.tab.is_some() && last.tab == self.notebook_tab_id(file)).then_some(last)
    }

    /// Opens the notebook whose kernel the row of `key` is about, which stays until it's
    /// dismissed: its process's number is there. No agent has anything to do with it. Its own
    /// tab comes forward under whichever name; with that closed, what has its name is opened
    /// only where it's a notebook and no link, and nothing of the kernel is said of it.
    pub(super) fn open_kernels_notebook(&mut self, key: &str) {
        let Some((path, tab)) = self.kernel_rows.get(key).cloned() else {
            self.say(crate::inbox::GONE);
            return;
        };
        let own = (self.editors.iter()).find(|e| Some(e.object) == tab);
        let own = own.and_then(|e| e.buffer.path()).map(Path::to_path_buf);
        // One past the size a page is made of opens as text, and isn't read here either.
        let page = crate::editor::LARGE as u64;
        let is_notebook = || {
            let mut tabs = self.editors.iter();
            if let Some(tab) = tabs.find(|e| e.buffer.path() == Some(path.as_path())) {
                return tab.notebook.is_some();
            }
            std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= page)
                && std::fs::read_to_string(&path)
                    .is_ok_and(|text| cellix_doc::notebook::Notebook::read(&text).is_ok())
        };
        let found = own.or_else(|| is_notebook().then(|| path.clone()));
        let Some(path) = found else {
            let name = self.relative(&path);
            self.say(format!("{name} isn't there any more"));
            return;
        };
        match self.open(&path) {
            Ok(()) => self.keep_keys_in_file(),
            Err(e) => self.say(format!("Could not open {}: {e}", path.display())),
        }
    }

    /// Whether a close, of `file`'s tab, or a quit is held for a kernel nobody saw end, which it
    /// found on its way and no window has shown yet. It ends as a Cancel leaves it, once.
    fn held_by_unsure(&mut self, file: Option<&Path>) -> bool {
        let mut said = Vec::new();
        for unsure in &mut self.unsure {
            if !unsure.held && file.is_none_or(|file| file == unsure.file) {
                unsure.held = true;
                said.push(unsure.words.clone());
            }
        }
        if said.is_empty() {
            return false;
        }
        self.choose(Choice::Cancel);
        self.say(said.join(". "));
        true
    }

    /// Which of them the draw just made says at its foot, for `tell_unsure`, and whether in full.
    pub(super) fn note_unsure_drawn(&self, grid: &Grid, record: &Recording) {
        let foot = match self.unsure.is_empty() {
            true => String::new(),
            false => grid.row_text(grid.height().saturating_sub(1)),
        };
        let says = |unsure: &Unsure| {
            let short = || (unsure.number).is_some_and(|n| foot.contains(&unsure_short(n)));
            let whole = foot.contains(&unsure.words);
            (whole || short()).then_some((unsure.id, whole))
        };
        let ids: Vec<(u64, bool)> = self.unsure.iter().filter_map(says).collect();
        let mut drawn = self.view.unsure_drawn.borrow_mut();
        if ids.is_empty() {
            *drawn = None;
        } else if drawn.as_ref().is_none_or(|(_, was)| *was != ids) {
            *drawn = Some((record.draws().number(), ids));
        }
    }

    /// The person was told of those a window has shown them, written to its terminal or
    /// acknowledged, while it could be seen.
    fn tell_unsure(&mut self) {
        if self.unsure.is_empty() {
            return;
        }
        let views = self.views.parked_views().chain([&self.view]);
        let told: Vec<(u64, bool)> = views.flat_map(View::unsure_shown).collect();
        // In short, the exit still says it in full.
        for (id, _) in told.iter().filter(|(_, whole)| *whole) {
            crate::kernel::told_of(*id);
        }
        let of = |unsure: &Unsure| told.iter().any(|(id, _)| *id == unsure.id);
        let stands = (self.unsure.iter())
            .any(|unsure| of(unsure) && self.message.borrow().contains(&unsure.words));
        self.unsure.retain(|unsure| !of(unsure));
        // The next takes the place of the one that's told, and no other message's.
        if stands {
            self.say_unsure();
        }
    }

    /// Says again, to a window that came, what none has shown.
    pub(super) fn say_unsure(&self) {
        if !self.unsure.is_empty() {
            let mut words: Vec<&str> = self.unsure.iter().map(|u| u.words.as_str()).collect();
            let mut seen = std::collections::HashSet::new();
            words.retain(|words| seen.insert(*words));
            self.say(words.join(". "));
        }
    }

    /// Takes in the kernels that have ended, and goes on with the close or quit that waited.
    pub(super) fn poll_stopping(&mut self) -> bool {
        self.tell_unsure();
        let mut ended = Vec::new();
        self.stopping.retain(|kernel| {
            let stopped = match kernel.stopped.try_recv() {
                Ok(stopped) => stopped,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => Stopped {
                    said: Vec::new(),
                    end: End::Unsure(None),
                    id: kernel.id,
                },
            };
            ended.push((kernel.file.clone(), kernel.tab, kernel.note, stopped));
            false
        });
        if ended.is_empty() {
            return false;
        }
        let mut unsure = Vec::new();
        for (file, tab, note, stopped) in ended {
            for event in stopped.said {
                // That it couldn't start is nothing to offer help with once it's stopped.
                if matches!(
                    event,
                    KernelEvent::Output(..) | KernelEvent::Clear(_) | KernelEvent::Done(..)
                ) {
                    self.kernel_event(&file, event);
                }
            }
            self.stop_cells(&file, note);
            if let End::Unsure(_) = stopped.end {
                unsure.push(stopped.id);
            }
            self.note_end_of(&file, tab, Some((stopped.id, stopped.end)));
        }
        self.go_on(!unsure.is_empty());
        if !unsure.is_empty() {
            let mut said: Vec<&str> = (self.unsure.iter())
                .filter(|one| unsure.contains(&one.id))
                .map(|one| one.words.as_str())
                .collect();
            let mut seen = std::collections::HashSet::new();
            said.retain(|words| seen.insert(*words));
            self.say(said.join(". "));
        }
        true
    }

    /// The close or quit that waited is asked for again from the start, so whatever changed
    /// meanwhile, such as a result that couldn't be saved, is asked about. It doesn't go on
    /// past a kernel nobody saw end: the person reads that first.
    fn go_on(&mut self, unsure: bool) {
        let Some(going) = self.going.take() else {
            return;
        };
        let up = self.raised.as_ref().map(|raised| raised.id);
        if self.asking.is_none() || up != going.question {
            return;
        }
        let at = (going.tab).and_then(|tab| self.editors.iter().position(|e| e.object == tab));
        let file = at.and_then(|at| self.editors[at].buffer.path().map(Path::to_path_buf));
        if !unsure && self.stops_for(going.leaving, file.as_deref()) {
            self.going = Some(going);
            return;
        }
        self.asking = None;
        self.raised = None;
        if unsure || (going.leaving == Leaving::CloseTab && at.is_none()) {
            // As a Cancel leaves it. It was held for them now, so the next isn't.
            self.with_view(going.view, |app| {
                if !(unsure && app.held_by_unsure(None)) {
                    app.choose(Choice::Cancel);
                }
            });
            return;
        }
        self.with_view(going.view, |app| match going.leaving {
            Leaving::CloseTab => app.in_front(at, |app| app.run_here(Command::CloseTab)),
            Leaving::Quit => app.run_here(Command::Quit),
        });
        // A key meant for the one before never answers a question that takes its place.
        if self.asking.is_some()
            && let Some(raised) = self.raised.as_mut()
        {
            raised.reasked = true;
        }
    }

    /// The results that aren't in their files now.
    pub(super) fn results_left(&self) -> Vec<Left> {
        (self.editors.iter())
            .filter_map(|editor| {
                let book = editor.notebook.as_ref().filter(|book| book.unsaved())?;
                Some(Left {
                    tab: editor.object,
                    revision: editor.buffer.revision(),
                    runs: book.waiting(),
                })
            })
            .collect()
    }

    /// Those that a question about `leaving` is over: the tab in front's own, or all.
    pub(super) fn results_for(&self, leaving: Leaving) -> Vec<Left> {
        let front = self.editors.get(self.active()).map(|e| e.object);
        let mut left = self.results_left();
        left.retain(|own| leaving == Leaving::Quit || Some(own.tab) == front);
        left
    }

    /// Whether this window's Don't Save, for this way out, was about these very results.
    pub(super) fn agreed_to(&self, leaving: Leaving, own: &Left) -> bool {
        self.results_agreed.as_ref().is_some_and(|agreed| {
            agreed.view == self.views.current
                && agreed.leaving == leaving
                && agreed.results.contains(own)
        })
    }

    /// The one check before a tab goes, whichever way: what has come from the kernels is taken
    /// in and saved first. Then cells that run or stop are asked about, and so are results that
    /// aren't in the file, unless the person's Don't Save was about these very ones.
    pub(super) fn clear_to_close(&mut self, index: usize) -> Option<Cleared> {
        self.save_results();
        let object = self.editors.get(index)?.object;
        let file = self.editors[index].buffer.path().map(Path::to_path_buf);
        if file.is_some_and(|file| self.held_by_unsure(Some(&file))) {
            return None;
        }
        if !self.notebook_busy(&self.editors[index]) {
            return Some(Cleared(object));
        }
        self.in_front(Some(index), |app| {
            if app.asks_to_stop_cells(Leaving::CloseTab) {
                return None;
            }
            let left = app.results_left();
            let own = left.iter().find(|own| own.tab == object);
            if own.is_none_or(|own| app.agreed_to(Leaving::CloseTab, own)) {
                return Some(Cleared(object));
            }
            app.confirm_leaving(Leaving::CloseTab);
            None
        })
    }

    /// Takes a tab out, and stops the kernel its notebook had. No other code does.
    pub(super) fn take_tab(&mut self, Cleared(object): Cleared) -> Option<Editor> {
        let index = self.editors.iter().position(|e| e.object == object)?;
        let taken = self.editors.remove(index);
        self.results_told.retain(|(_, own)| own.tab != object);
        self.stop_closed_kernels();
        Some(taken)
    }

    /// The same check before Cellix goes, with every tab.
    pub(super) fn clear_to_quit(&mut self) -> bool {
        self.save_results();
        if self.held_by_unsure(None) || self.asks_to_stop_cells(Leaving::Quit) {
            return false;
        }
        let left = self.results_left();
        if left.iter().all(|own| self.agreed_to(Leaving::Quit, own)) {
            return true;
        }
        self.confirm_leaving(Leaving::Quit);
        false
    }

    /// The check before a tab goes for a state window's Don't Save, which names a revision and
    /// so can't say that its results were known. Where they aren't in the file this window is
    /// told of them, as an error, and only the same request again, over the same text and
    /// results, is an answer to them, for that once.
    pub(super) fn clear_to_discard(&mut self, index: usize) -> Result<Option<Cleared>, String> {
        self.save_results();
        let (tab, view) = (self.editors[index].object, self.views.current);
        if let Some(own) = self.results_left().into_iter().find(|own| own.tab == tab) {
            let told = (self.results_told.iter()).position(|(by, was)| (*by, was) == (view, &own));
            self.results_told
                .retain(|(by, was)| (*by, was.tab) != (view, tab));
            if told.is_none() {
                self.results_told.push((view, own));
                return Err(format!(
                    "{} has results that aren't in its file: decide again",
                    self.editors[index].title()
                ));
            }
            self.results_agreed = Some(Agreed {
                view,
                leaving: Leaving::CloseTab,
                results: vec![own],
            });
        }
        // Where it asks, its question stands in every window, and the document until it's answered.
        let cleared = self.as_person(|app| app.clear_to_close(index));
        self.results_agreed = None;
        Ok(cleared)
    }

    /// A window went: a close or quit it had asked for goes with it, with its question, and is
    /// never done for another window. Kernels told to stop still do, and are saved.
    pub(super) fn retire_leaving(&mut self, view: ViewId) {
        self.results_told.retain(|(by, _)| *by != view);
        if (self.results_agreed.take_if(|agreed| agreed.view == view)).is_some() {
            self.discard_agreed.clear();
        }
        let asks = self
            .raised
            .as_ref()
            .is_some_and(|raised| raised.view == view)
            && self.asks_about_cells();
        let waits = self.going.take_if(|going| going.view == view).is_some();
        if asks || waits {
            self.asking = None;
            self.raised = None;
        }
    }

    /// Whether the question up is about stopping cells, or that they're being stopped.
    pub(super) fn asks_about_cells(&self) -> bool {
        let up = self.raised.as_ref().map(|raised| raised.id);
        let waits = up.is_some() && self.going.as_ref().is_some_and(|g| g.question == up);
        waits
            || self.asking.as_ref().is_some_and(|confirm| {
                (confirm.buttons.iter()).any(|(_, choice)| matches!(choice, Choice::StopCells(..)))
            })
    }

    /// Whether the notebook `file` may have a kernel started now. Where the last one may still
    /// run, the person is asked, once for each such kernel; `cells` run on their yes.
    pub(super) fn may_start_kernel(&mut self, file: &Path, cells: &[(usize, String)]) -> bool {
        if self.kernels.contains_key(file) {
            return true;
        }
        if self.stopping.iter().any(|kernel| kernel.file == file) {
            self.say("The kernel is still stopping: run the cell again once it has");
            return false;
        }
        if self.new_kernel_agreed.as_deref() == Some(file) {
            return true;
        }
        let Some(last) = self.unconfirmed_here(file) else {
            return true;
        };
        let detail = self.unsure_line(file, last.number);
        self.put_question(Confirm {
            title: format!("Start a new kernel for {}?", name_of(file)),
            detail: format!("{detail}."),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                (
                    "Start New Kernel",
                    Choice::NewKernel(file.to_path_buf(), cells.to_vec()),
                ),
            ],
            selected: 0,
        });
        false
    }

    /// The yes to it: the cells asked about run, where they still hold what they did. It's for
    /// this attempt alone, and the warning stays until a kernel has started.
    pub(super) fn start_new_kernel(&mut self, file: &Path, cells: Vec<(usize, String)>) {
        if self.active_file().as_deref() != Some(file) {
            return;
        }
        let editor = self.editors.get(self.active());
        let cells: Vec<_> = (cells.into_iter())
            .filter(|(cell, code)| {
                editor.and_then(|e| e.code_of(*cell)).as_deref() == Some(code.as_str())
            })
            .collect();
        if cells.is_empty() {
            self.say("The cell changed meanwhile, so nothing was run: run it again");
            return;
        }
        self.new_kernel_agreed = Some(file.to_path_buf());
        self.start_cells(cells);
        self.new_kernel_agreed = None;
    }
}
