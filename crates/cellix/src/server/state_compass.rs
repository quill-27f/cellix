//! Compass on the state route (1.32): a window that reads it is sent what this workspace's
//! Compass read and is doing, whole, first in its snapshot and again whenever it changed, and
//! its presses act on `COMPASS`. A window below 1.32 is never sent it, and its presses are
//! refused.
//!
//! What Compass holds is read again at most every `LOOK`, and after each press, rather than
//! on every batch: projects are read off a thread every few seconds, so a window is no later
//! than that, and a batch isn't held up by copying every project to see whether one changed.
//!
//! A research paper's figures (1.40) are this window's alone: asked for with
//! `Press::Pictures`, each is decoded off the loop for the window's own cell, as the frame
//! route's page has them decoded for its own, and its bitmap goes before the batch whose
//! Compass names it in `Shown::pictures`. A window on cells draws none and is sent none.

mod target;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use target::Reading;

use cellix_render::Bitmap;
use cellix_review::compass::Shown;
use cellix_wire::compass::Pictured;
use cellix_wire::compass::{RunWatch, Samples};
use cellix_wire::state::{Change, Object};
use cellix_wire::{ServerMsg, ledger};

use crate::App;
use crate::rendered::Figure;

/// How often what Compass holds is looked at again for a window.
const LOOK: Duration = Duration::from_millis(250);

/// A figure decoded for a cell, as its thread hands it back.
type Decoded = ((u32, u32), PathBuf, Option<Figure>);

/// Only the connection that requested the question can answer it,
/// and only while the notes that it names are unchanged.
struct Question {
    asked: u64,
    root: PathBuf,
    yes: bool,
    ids: Vec<String>,
}

/// What a state window was sent of Compass.
#[derive(Default)]
pub(crate) struct CompassLink {
    pub(super) sidebar: bool,
    /// A busy agent is stopped only by the window that asked, for the
    /// same run and the same session shown with it.
    stop: Option<(u64, String, usize)>,
    question: Option<Question>,
    chart: Option<RunWatch>,
    samples: BTreeMap<String, ((u64, u32, u64), cellix_wire::compass::RunHistory)>,
    pub(super) owed: bool,
    on: bool,
    /// Whether the window takes `Press::Pictures` (1.40).
    pictures: bool,
    sent: Option<Box<Reading>>,
    previous: Option<Box<Reading>>,
    looked: Option<Instant>,
    /// The projects whose figures the window asked for.
    asked: Vec<PathBuf>,
    /// The cell, in device pixels, the figures are decoded for: the window's, where it has
    /// pixels.
    cell: Option<(u32, u32)>,
    /// The figures decoded for that cell, by path: None where one couldn't be.
    figures: BTreeMap<PathBuf, Option<Figure>>,
    /// Those being decoded now.
    decoding: HashSet<PathBuf>,
    answers: Option<(crate::wake::Sender<Decoded>, Receiver<Decoded>)>,
    /// The figures' bitmaps the window holds, apart from its programs'.
    bitmaps: ledger::Sent,
    /// How many bytes of them it may hold.
    budget: usize,
    /// The bitmaps the last Compass reading names. All pictures in
    /// view go to the ledger together, so none can displace another.
    visible: Vec<Bitmap>,
    reserved: usize,
}

impl std::fmt::Debug for CompassLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompassLink")
            .field("on", &self.on)
            .field("asked", &self.asked)
            .field("cell", &self.cell)
            .field("figures", &self.figures.len())
            .finish_non_exhaustive()
    }
}

impl CompassLink {
    /// For a window that reads Compass where `on`, and its figures where `pictures`, over
    /// `link`: a quarter of what such a window holds of pictures may be figures.
    pub fn new(on: bool, pictures: bool, link: cellix_wire::Link) -> Self {
        let remote = link == cellix_wire::Link::Remote;
        let budget = if remote {
            ledger::REMOTE_BUDGET
        } else {
            ledger::LOCAL_BUDGET
        } / 4;
        Self {
            on,
            pictures,
            bitmaps: ledger::Sent::with_budget(budget),
            budget,
            ..Self::default()
        }
    }

    pub(super) fn offered_giver(&self, give: &cellix_wire::review::todos::Give) -> bool {
        self.shown_rows()
            .and_then(|s| s.give.as_ref())
            .is_some_and(|g| give.offered_by(g))
    }

    pub fn on(&self) -> bool {
        self.on
    }

    fn shown_rows(&self) -> Option<&Shown> {
        self.sent.as_ref().map(|s| &s.rows.shown)
    }

    /// Keep a press that crossed the next Compass update in flight. Compare
    /// with both readings so moving away and back cannot revive an old hit.
    pub(super) fn current(
        &self,
        app: &App,
        revision: u64,
        press: &cellix_wire::compass::Press,
    ) -> bool {
        let Some(latest) = self.sent.as_ref() else {
            return false;
        };
        if latest.rows.shown.too_large {
            return false;
        }
        let offered = if revision == latest.rows.revision {
            latest
        } else {
            let Some(previous) = self.previous.as_ref() else {
                return false;
            };
            if previous.rows.revision != revision
                || previous.rows.shown.too_large
                || !previous.matches(&latest.rows, latest.tab, press)
            {
                return false;
            }
            previous
        };
        if !offered.matches(app.compass(), app.catch_up_tab_id(), press) {
            return false;
        }
        if let cellix_wire::compass::Press::Answer { root, id, .. } = press {
            return Self::still_waiting(&offered.rows.shown, root, std::iter::once(id.as_str()));
        }
        true
    }

    /// The snapshot always supersedes the last offer, including after a resync.
    pub fn object(
        &mut self,
        app: &App,
        now: Instant,
        batch: u64,
        budget: &mut usize,
    ) -> Option<Object> {
        self.sent = None;
        self.previous = None;
        self.forget_question();
        self.stop = None;
        self.looked = None;
        self.offer(app, now, batch, budget).map(Object::Compass)
    }

    pub fn change(
        &mut self,
        app: &App,
        now: Instant,
        batch: u64,
        budget: &mut usize,
    ) -> Option<Change> {
        self.offer(app, now, batch, budget).map(Change::Compass)
    }

    fn offer(
        &mut self,
        app: &App,
        now: Instant,
        batch: u64,
        budget: &mut usize,
    ) -> Option<Box<Shown>> {
        if !self.on || self.looked.is_some_and(|at| now.duration_since(at) < LOOK) {
            return None;
        }
        self.owed = false;
        self.looked = Some(now);
        let mut shown = self.shown(app);
        let tab = self.sidebar.then(|| app.catch_up_tab_id()).flatten();
        if self
            .sent
            .as_ref()
            .is_some_and(|s| s.tab == tab && s.rows.shown == shown)
        {
            return None;
        }
        if self.sidebar {
            let limit = cellix_wire::compass::MOST_BYTES.min(super::state::BATCH_TEXT_MOST / 2);
            let mut cost = shown.cost(limit);
            if cost.is_none() && !shown.histories.is_empty() {
                shown.histories.clear();
                shown.chart_too_large = true;
                if self
                    .sent
                    .as_ref()
                    .is_some_and(|s| s.tab == tab && s.rows.shown == shown)
                {
                    return None;
                }
                cost = shown.cost(limit);
            }
            let cost = match cost {
                Some(cost) => cost,
                None => {
                    shown = Shown {
                        too_large: true,
                        ..Shown::default()
                    };
                    if self
                        .sent
                        .as_ref()
                        .is_some_and(|s| s.tab == tab && s.rows.shown == shown)
                    {
                        return None;
                    }
                    256
                }
            };
            if cost > *budget {
                self.owed = true;
                self.looked = None;
                return None;
            }
            *budget -= cost;
        }
        let next = Box::new(Reading {
            rows: cellix_components::compass::Replica {
                shown: shown.clone(),
                revision: batch,
                ..Default::default()
            },
            tab,
        });
        if self.question.as_ref().is_some_and(|q| {
            self.sent
                .as_ref()
                .is_none_or(|s| !s.same_notes(&next.rows, &q.root))
        }) {
            self.forget_question();
        }
        self.visible = shown
            .pictures
            .iter()
            .filter_map(|p| {
                let f = self.figures.get(&p.path)?.as_ref()?;
                (f.bitmap.id == p.bitmap).then(|| f.bitmap.clone())
            })
            .collect();
        let last = self.sent.replace(next);
        if self.sidebar {
            self.previous = last;
        }
        Some(Box::new(shown))
    }

    pub fn chart(&mut self, watch: Option<RunWatch>) -> Result<(), String> {
        if let Some(w) = &watch
            && !self.shown_rows().is_some_and(|s| Self::offered(s, w))
        {
            return Err("That run is no longer listed".into());
        }
        if self.chart.as_ref().map(|w| &w.root) != watch.as_ref().map(|w| &w.root) {
            self.samples.clear();
        }
        self.chart = watch;
        self.pressed();
        Ok(())
    }

    fn offered(shown: &Shown, watch: &RunWatch) -> bool {
        let Some(research) = shown
            .projects
            .iter()
            .find(|p| p.root == watch.root)
            .and_then(|p| p.research.as_ref())
        else {
            return false;
        };
        target::lists(research, watch)
    }

    fn read_chart(&mut self, shown: &mut Shown) {
        let Some(watch) = &self.chart else { return };
        if !Self::offered(shown, watch) {
            return;
        }
        self.samples.retain(|name, _| {
            watch.run.as_ref() == Some(name) || watch.pinned.as_ref() == Some(name)
        });
        for folder in [&watch.run, &watch.pinned].into_iter().flatten() {
            let file = watch.root.join("runs").join(folder).join("history.jsonl");
            let source = dunce::canonicalize(file)
                .ok()
                .filter(|p| p.starts_with(&watch.root))
                .and_then(|path| {
                    std::fs::metadata(&path)
                        .ok()
                        .filter(|m| m.is_file())
                        .map(|m| (path, m))
                });
            let Some((path, meta)) = source else {
                self.samples.remove(folder);
                shown.histories.push(Samples {
                    root: watch.root.clone(),
                    folder: folder.clone(),
                    history: Default::default(),
                });
                continue;
            };
            let stamp = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|s| (s.as_secs(), s.subsec_nanos(), meta.len()))
                .unwrap_or_default();
            if self
                .samples
                .get(folder)
                .is_none_or(|(was, _)| *was != stamp)
            {
                let history = cellix_review::compass::read_history(&path);
                self.samples.insert(folder.clone(), (stamp, history));
            }
            shown.histories.push(Samples {
                root: watch.root.clone(),
                folder: folder.clone(),
                history: self.samples[folder].1.clone(),
            });
        }
    }

    fn still_waiting<'a>(
        sent: &Shown,
        root: &Path,
        mut ids: impl Iterator<Item = &'a str>,
    ) -> bool {
        let Some(p) = sent.projects.iter().find(|p| p.root == root) else {
            return false;
        };
        let now: BTreeMap<_, _> = cellix_review::compass::notes(root)
            .into_iter()
            .filter(|n| !n.confirmed)
            .map(|n| (n.id.clone(), cellix_review::compass::note_event(n)))
            .collect();
        ids.all(|id| now.get(id).is_some_and(|n| p.events.contains(n)))
    }

    pub fn stop(&mut self, app: &mut App, out: &mut Vec<Change>) -> Result<(), String> {
        if self.stop.is_some() || app.state_question().is_some() {
            return Err("Answer the open question first".into());
        }
        let running = self
            .shown_rows()
            .and_then(|s| s.running.as_ref())
            .ok_or("That catch-up has ended")?;
        if let Some((tab, question)) = app.state_stop_catch_up()? {
            self.stop = Some((question.id, running.id.clone(), tab));
            out.push(Change::Question(question));
        }
        self.pressed();
        Ok(())
    }

    pub fn asked_stop(&self, id: u64) -> bool {
        self.stop.as_ref().is_some_and(|q| q.0 == id)
    }

    pub fn answer_stop(
        &mut self,
        app: &mut App,
        index: u32,
        ms: u32,
        out: &mut Vec<Change>,
    ) -> Result<(), String> {
        if index > 1 {
            return Err("Choose a button in the question".into());
        }
        let (id, run, tab) = self.stop.take().ok_or("That question is gone")?;
        out.push(Change::Gone(id));
        if index == 1 {
            self.pressed();
            app.confirm_catch_up_stop(&run, tab, ms)?;
        }
        Ok(())
    }

    pub fn forget_question(&mut self) {
        self.question = None;
    }

    pub fn ask_all(&mut self, root: PathBuf, yes: bool, asked: u64) -> Result<(), String> {
        self.question = None;
        let Some(p) = self
            .shown_rows()
            .and_then(|s| s.projects.iter().find(|p| p.root == root))
        else {
            return Err("That project is no longer tracked".into());
        };
        let ids: Vec<_> = cellix_components::compass::view::review_notes(p)
            .into_iter()
            .map(|i| p.events[i].id.clone())
            .collect();
        if ids.is_empty() {
            return Err("There are no notes left to review".into());
        }
        self.question = Some(Question {
            root,
            ids,
            asked,
            yes,
        });
        Ok(())
    }

    pub fn answer_all(&mut self, app: &mut App, asked: u64, confirm: bool) -> Result<(), String> {
        let q = self
            .question
            .take()
            .filter(|q| q.asked == asked)
            .ok_or("That question is no longer open here")?;
        if confirm {
            self.pressed();
            if !self
                .shown_rows()
                .is_some_and(|s| Self::still_waiting(s, &q.root, q.ids.iter().map(String::as_str)))
            {
                return Err("The notes changed. Review them again".into());
            }
            app.answer_listed_notes(&q.root, &q.ids, q.yes);
        }
        Ok(())
    }

    /// A press was taken: what it changed goes in the next batch.
    pub fn pressed(&mut self) {
        self.looked = None;
    }

    /// The window asked for the figures of the project at `root`: each is decoded for its
    /// cell, where it has pixels, and comes in a batch after.
    pub fn want_pictures(&mut self, app: &App, root: &Path) -> Result<(), String> {
        if !self.pictures {
            return Err("Not something this server does".into());
        }
        let paths = app.state_compass_figures(root)?;
        if !self.asked.iter().any(|r| r == root) {
            self.asked.push(root.to_path_buf());
        }
        self.recell(app);
        self.decode(paths);
        Ok(())
    }

    /// Takes in the figures decoded since it last looked: whether any came, so the window's
    /// Compass is looked at again at once.
    pub fn poll(&mut self) -> bool {
        let Some((_, answers)) = &self.answers else {
            return false;
        };
        let mut came = false;
        while let Ok((cell, path, figure)) = answers.try_recv() {
            if Some(cell) != self.cell {
                continue;
            }
            self.decoding.remove(&path);
            self.figures.insert(path, figure);
            came = true;
        }
        if came {
            self.looked = None;
        }
        came
    }

    /// One quarter of the ledger for both surfaces. Each gets half
    /// when both need it. Lend the rest to pages after the actual RGBA
    /// bytes of the chart and figures, including the last offer in
    /// flight. A newly requested chart waits for resized pages.
    pub fn preview_room(&self) -> usize {
        let mut room = self.budget / 2;
        for figure in self.figures.values().flatten() {
            let len = figure.bitmap.pixels.len();
            if len <= room {
                room -= len;
            }
        }
        let held: usize = self.visible.iter().map(|b| b.pixels.len()).sum();
        // Finish shrinking an existing full-size Compass offer first.
        if held > self.budget / 2 {
            return 0;
        }
        (self.budget / 2 + room).min(self.budget - held)
    }

    pub fn reserve(&mut self, used: usize, watching: bool) {
        let reserved = if watching {
            used.max(self.budget / 2)
        } else {
            used
        };
        if self.reserved != reserved {
            self.reserved = reserved;
            self.looked = None;
        }
    }

    pub fn take_bitmaps<'a>(
        &'a mut self,
        pages: impl Iterator<Item = &'a Bitmap>,
    ) -> Vec<ServerMsg> {
        let heads = self.bitmaps.name(self.visible.iter().chain(pages));
        let forget = self.bitmaps.take_forget();
        let forget = (!forget.is_empty()).then_some(ServerMsg::ForgetBitmaps(forget));
        forget
            .into_iter()
            .chain(heads.into_iter().map(ServerMsg::Bitmap))
            .collect()
    }

    /// What Compass holds, with the figures decoded for this window: those that fit what it
    /// may hold, their bitmaps named to go before it.
    fn shown(&mut self, app: &App) -> Shown {
        let mut shown = app.state_compass();
        self.read_chart(&mut shown);
        if self.asked.is_empty() {
            return shown;
        }
        if self.recell(app) {
            let asked = self.asked.clone();
            for root in asked {
                if let Ok(paths) = app.state_compass_figures(&root) {
                    self.decode(paths);
                }
            }
        }
        let mut room = self.budget.saturating_sub(self.reserved);
        for (path, figure) in &self.figures {
            let Some(figure) = figure else {
                continue;
            };
            let size = figure.bitmap.pixels.len();
            if size > room {
                continue;
            }
            room -= size;
            shown.pictures.push(Pictured {
                path: path.clone(),
                bitmap: figure.bitmap.id,
                width: figure.width,
                height: figure.height,
            });
        }
        shown
    }

    /// Takes the window's cell as it is now: whether it changed, letting go of what was
    /// decoded for the one before.
    fn recell(&mut self, app: &App) -> bool {
        let measure = app.measure();
        let cell = measure.cell_pixels().filter(|_| !measure.in_cells());
        if cell == self.cell {
            return false;
        }
        self.cell = cell;
        self.figures.clear();
        self.decoding.clear();
        true
    }

    /// Decodes those of `paths` not decoded or being decoded for the cell, on a thread of
    /// their own, as a PDF's first page may take a while to draw.
    fn decode(&mut self, paths: Vec<PathBuf>) {
        let Some(cell) = self.cell else {
            return;
        };
        let paths: Vec<PathBuf> = (paths.into_iter())
            .filter(|p| !self.figures.contains_key(p) && !self.decoding.contains(p))
            .collect();
        if paths.is_empty() {
            return;
        }
        self.decoding.extend(paths.iter().cloned());
        let (tell, _) = self.answers.get_or_insert_with(crate::wake::channel);
        let tell = tell.clone();
        let size = cellix_components::compass::view::FIGURE_SIZE;
        let spawned = std::thread::Builder::new()
            .name("compass-figures".into())
            .spawn(move || {
                for path in paths {
                    let figure = crate::rendered::thumbnail(&path, cell, size);
                    if tell.send((cell, path, figure)).is_err() {
                        return;
                    }
                }
            });
        if spawned.is_err() {
            self.decoding.clear();
        }
    }
}
