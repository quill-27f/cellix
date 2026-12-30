//! Compass's tracked projects and when the person last looked at each, kept machine-wide in
//! the person's settings file under `compass`, as other picks are. The read model is
//! `cellix_review::compass`.
//!
//! A window keeps what's tracked and the projects as last read (`Compass`). They're read on a
//! thread of its own (`Worker`), never on a frame: at once when tracking changes, when a
//! tracked project's notes or HEAD change (looked at every few seconds), and once a minute
//! for the rest, which `Cache` makes cheap while nothing changed.

pub mod live;
mod runtime;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use cellix_review::compass::{
    self as model, Cache, Drift, Kind, Project, SETTINGS_KEY, Since, Status, Tracked, Tracking,
};

pub use cellix_review::compass::{LocalBrief, Running, Waiting};

use crate::settings::Settings;

/// The same workspace evidence and approval snapshot used by the native view and CLI.
pub fn read_project(tracked: &Tracked, now: u64) -> Project {
    model::read_with_runtime(tracked, now, runtime::read)
}

fn cached_project(cache: &mut Cache, tracked: &Tracked, now: u64) -> Project {
    cache.read_with_runtime(tracked, now, runtime::stamp(&tracked.folder), runtime::read)
}

/// What the person tracks, from their settings file.
pub fn load() -> Tracking {
    match Settings::user_file() {
        Some(file) => Tracking::from_settings(&file),
        None => Tracking::default(),
    }
}

#[cfg(test)]
fn save_in(file: &Path, tracking: &Tracking) -> io::Result<()> {
    edit_file(file, |latest| *latest = tracking.clone())
}

/// Tracks `folder` in the shared record, as the CLI asks: the operation lands in the
/// latest record, never a snapshot the CLI read a while ago.
pub fn track_cli(folder: &Path, kind: Kind, finished: bool) -> io::Result<()> {
    let file = Settings::user_file().ok_or(io::ErrorKind::NotFound)?;
    edit_file(&file, |latest| {
        latest.track(Tracked {
            folder: folder.to_path_buf(),
            kind,
            finished,
        });
    })
}

/// Enroll a saved project in Compass, preserving the person's existing tracking
/// choices. Scientific modules also enable the existing research reports.
pub fn track_harness(folder: &Path, scientific: bool) -> io::Result<()> {
    let file = Settings::user_file().ok_or(io::ErrorKind::NotFound)?;
    edit_file(&file, |latest| {
        if let Some(project) = latest.tracked.iter_mut().find(|t| t.folder == folder) {
            if scientific {
                project.kind = Kind::Research;
            }
        } else {
            latest.track(Tracked {
                folder: folder.to_path_buf(),
                kind: if scientific {
                    Kind::Research
                } else {
                    Kind::Product
                },
                finished: false,
            });
        }
    })
}

/// Stops tracking `folder` in the shared record, as `track_cli` does.
pub fn untrack_cli(folder: &Path) -> io::Result<bool> {
    let file = Settings::user_file().ok_or(io::ErrorKind::NotFound)?;
    let mut gone = false;
    edit_file(&file, |latest| {
        gone = latest.untrack(folder);
    })?;
    Ok(gone)
}

/// The person looked at these projects, in the latest shared record, and only for the
/// folders it still tracks.
pub fn look_cli(roots: &[PathBuf]) -> io::Result<()> {
    let file = Settings::user_file().ok_or(io::ErrorKind::NotFound)?;
    look_in(&file, roots)
}

/// `look_cli`'s own work, on a named file, for tests.
fn look_in(file: &Path, roots: &[PathBuf]) -> io::Result<()> {
    let now = now_ms();
    edit_file(file, |latest| {
        for root in roots {
            if latest.tracked.iter().any(|t| t.folder == *root) {
                latest.look(root, now);
            }
        }
    })
}

/// How agents record for Compass: the skill's section on it, for `cellix compass --skill`.
pub fn guide() -> &'static str {
    let skill = crate::plugin::AGENT_SKILL;
    let Some(start) = skill.find(GUIDE_HEADING) else {
        return skill;
    };
    let rest = &skill[start..];
    let end = rest[GUIDE_HEADING.len()..]
        .find("\n## ")
        .map_or(rest.len(), |at| at + GUIDE_HEADING.len() + 1);
    &rest[..end]
}

/// The heading of the skill's section on Compass.
const GUIDE_HEADING: &str = "## Record why, for Compass";
/// The heading, inside it, of what an agent catching a project up does.
const CATCH_UP_HEADING: &str = "### Catching up";

/// What an agent started to catch a project up is told: the skill's "Catching up", so the
/// two never differ, and where an earlier catch-up finished, to read only what came after.
/// `since` is that one's day, `yyyy-mm-dd`.
pub fn catch_up_prompt(since: Option<&str>) -> String {
    let guide = guide();
    let steps = guide.find(CATCH_UP_HEADING).map_or("", |start| {
        let rest = &guide[start + CATCH_UP_HEADING.len()..];
        let end = section_end(rest);
        let rest = &rest[..end];
        // From its first step: what leads up to them is said for the skill's reader.
        rest[rest.find("1. ").unwrap_or(0)..].trim()
    });
    let mut prompt = String::from(
        "Catch Compass up on this project's history: find the reasons its history holds that \
         nobody recorded, and note them.\n\n",
    );
    prompt.push_str(steps);
    if let Some(day) = since {
        prompt.push_str(&format!(
            "\n\nCompass was caught up on {day}. For the notes, read only what came after \
             it (`git log --since={day}`, and the files' changes since), and don't note \
             again what `cellix compass --json` already has. The research files take their \
             data from wherever their runs' logs still hold it, however far back that is: \
             the day's cutoff is for the notes alone."
        ));
    }
    prompt.push('\n');
    prompt
}

/// Where a section of the skill ends: at the next heading of its level or above.
fn section_end(rest: &str) -> usize {
    [rest.find("\n## "), rest.find("\n### ")]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(rest.len())
}

/// The heading, inside the skill's Compass section, of what a literature scout does.
const SCOUT_HEADING: &str = "### Scouting the literature";

/// What an agent started to scout the literature is told: the skill's "Scouting the
/// literature", from its first step, so the two never differ.
pub fn scout_prompt() -> String {
    let guide = guide();
    let steps = guide.find(SCOUT_HEADING).map_or("", |start| {
        let rest = &guide[start + SCOUT_HEADING.len()..];
        let rest = &rest[..section_end(rest)];
        rest[rest.find("1. ").unwrap_or(0)..].trim()
    });
    let mut prompt = String::from(
        "Scout the literature for this research project: find what recent papers report on \
         its task and benchmark, and what's worth trying to beat them.\n\n",
    );
    prompt.push_str(steps);
    prompt.push('\n');
    prompt
}

/// Now, in milliseconds since the epoch, as the read model's times are.
pub use cellix_components::compass::now_ms;

/// The folder a workspace is tracked as: its repository's root, as `cellix compass track`
/// takes it.
pub fn project_folder(folder: &Path) -> PathBuf {
    let roots = cellix_agent::hook::workspaces(folder);
    roots
        .get(1)
        .or(roots.first())
        .cloned()
        .unwrap_or_else(|| folder.to_path_buf())
}

/// How often the thread looks for a tracked project's notes or HEAD changing.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// How often it reads every project whether or not anything it looked at changed.
const READ_EVERY: Duration = Duration::from_secs(60);

/// Two windows' look times, reconciled: with a settings file they share, each project
/// keeps the later look, so one window never writes the other's newer time away; without
/// one, the window's own record stands, since nothing else saw the project.
fn merge_seen(
    local: &std::collections::BTreeMap<String, u64>,
    incoming: &std::collections::BTreeMap<String, u64>,
    tracked: &[Tracked],
    shared: bool,
) -> std::collections::BTreeMap<String, u64> {
    if !shared {
        return local.clone();
    }
    // The latest record's own map, over the folders it still tracks, with this
    // window's newer looks standing over it: an untracked folder keeps no entry,
    // from either side, so an explicit untrack is never undone.
    let mut seen = std::collections::BTreeMap::new();
    for tracked in tracked {
        let key = tracked.folder.display().to_string();
        let at = match (local.get(&key), incoming.get(&key)) {
            (Some(local), Some(incoming)) => Some((*local).max(*incoming)),
            (Some(local), None) => Some(*local),
            (None, Some(incoming)) => Some(*incoming),
            (None, None) => None,
        };
        if let Some(at) = at {
            seen.insert(key, at);
        }
    }
    seen
}

/// Writes `edit` into the latest record of the shared settings file: the file is read,
/// changed, and saved as one, under the common settings lock, so two Cellixes' edits
/// never lose each other, however they interleave.
fn edit_file(file: &Path, edit: impl FnOnce(&mut Tracking)) -> io::Result<()> {
    crate::integrations::with_settings_lock(file, || {
        let mut settings = crate::integrations::read_settings(file)?;
        let mut latest = match settings.remove(SETTINGS_KEY) {
            Some(value) => serde_json::from_value(value).map_err(io::Error::other)?,
            None => Tracking::default(),
        };
        edit(&mut latest);
        let value = serde_json::to_value(&latest).map_err(io::Error::other)?;
        settings.insert(SETTINGS_KEY.to_string(), value);
        crate::integrations::write_settings_raw(file, &settings)
    })
}

/// What a window asks of its thread.
enum Ask {
    BriefAction(
        PathBuf,
        Vec<model::brief::Recommendation>,
        cellix_review::brief_actions::Action,
        Option<String>,
    ),
    /// Read what's tracked now, at once.
    Read(Tracking),
    /// Compare a project's plan as it was with now.
    Drift(Tracked, Since),
    /// Read a paper's figure small enough for its page: a cell's pixels, and the columns
    /// and rows it may take.
    Picture(PathBuf, (u32, u32), (f32, f32)),
}

/// What the thread hands back.
enum Answer {
    BriefAction(PathBuf, Result<Vec<String>, String>),
    /// What's tracked, and each project in that order.
    Read(Tracking, Vec<Project>),
    Drift(PathBuf, Since, Option<Drift>),
    Picture(PathBuf, Option<crate::rendered::Figure>),
}

/// The thread that reads tracked projects for a window.
struct Worker {
    asks: mpsc::Sender<Ask>,
    answers: Receiver<Answer>,
}

impl Worker {
    fn start(file: Option<PathBuf>, tracking: Tracking) -> Self {
        let (asks, asked) = mpsc::channel();
        let (tell, answers) = crate::wake::channel();
        let _ = std::thread::Builder::new()
            .name("compass".into())
            .spawn(move || work(file, tracking, &asked, &tell));
        Self { asks, answers }
    }
}

/// What says a project's notes, HEAD or to-dos changed, without reading them: their files'
/// times and lengths.
type Sign = Vec<Option<(SystemTime, u64)>>;

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// Where a folder's git keeps its HEAD and the log of where HEAD went: `.git` itself, or
/// what a worktree's `.git` file names.
fn git_dir(root: &Path) -> PathBuf {
    let dot = root.join(".git");
    if let Ok(text) = std::fs::read_to_string(&dot)
        && let Some(dir) = text.trim().strip_prefix("gitdir:")
    {
        return root.join(dir.trim());
    }
    dot
}

fn sign_of(tracking: &Tracking) -> Sign {
    let mut sign = Vec::new();
    for tracked in &tracking.tracked {
        let git = git_dir(&tracked.folder);
        sign.push(model::harness_stamp(&tracked.folder));
        sign.push(runtime::stamp(&tracked.folder));
        if tracked.kind == Kind::Research {
            sign.extend(model::architecture::stamps(&tracked.folder));
        }
        sign.push(stamp(&model::log_file(&tracked.folder)));
        sign.push(stamp(&git.join("HEAD")));
        sign.push(stamp(&git.join("logs/HEAD")));
        sign.push(stamp(&tracked.folder.join(".cellix/todos.jsonl")));
        sign.push(stamp(&tracked.folder.join(".cellix/tasks.jsonl")));
    }
    sign
}

/// Request the displayed recommendations against one exact approved revision.
/// The admission step continues to require a separately authorized worker.
#[cfg(unix)]
pub fn request_recommendations(
    root: &Path,
    revision: &str,
    ids: &[&str],
) -> io::Result<Vec<String>> {
    if ids.is_empty() || ids.len() > 5 {
        return Err(io::Error::other("Choose one to five recommendation IDs."));
    }
    let tracking = load();
    let tracked = tracking
        .tracked
        .iter()
        .find(|t| t.folder == root)
        .ok_or_else(|| io::Error::other("Open this workspace in Compass first."))?;
    let report = model::brief::read(&read_project(tracked, cellix_review::todos::now()));
    let recommendations = ids
        .iter()
        .map(|id| {
            report
                .recommendations
                .iter()
                .find(|rec| rec.id == *id)
                .cloned()
                .ok_or_else(|| io::Error::other("Recommendation changed. Refresh the Brief."))
        })
        .collect::<io::Result<Vec<_>>>()?;
    apply_recommendations(
        root,
        &recommendations,
        cellix_review::brief_actions::Action::Request,
        Some(revision),
    )
}

/// Scheduling needs an approved revision and must never create unpinned work.
#[cfg(not(unix))]
pub fn request_recommendations(
    _root: &Path,
    _revision: &str,
    _ids: &[&str],
) -> io::Result<Vec<String>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Scheduling work requires harness approvals on a Unix host.",
    ))
}

fn apply_recommendations(
    root: &Path,
    recommendations: &[model::brief::Recommendation],
    action: cellix_review::brief_actions::Action,
    revision: Option<&str>,
) -> io::Result<Vec<String>> {
    #[cfg(unix)]
    if let (cellix_review::brief_actions::Action::Request, Some(selected)) = (action, revision) {
        let history = crate::harness_revisions::History::read(root)?;
        if history.head() != Some(selected) {
            return Err(io::Error::other(
                "The approved revision changed. Refresh the Brief before requesting work.",
            ));
        }
    }
    let result =
        cellix_review::brief_actions::apply_many_with(root, recommendations, action, read_project)?;
    #[cfg(unix)]
    if let (cellix_review::brief_actions::Action::Request, Some(selected)) = (action, revision) {
        for rec in recommendations {
            crate::harness_revisions::pin_recommendation(root, selected, rec).map_err(|error| {
                io::Error::other(format!(
                    "Linked To-do brief-{}. Assignment awaits review: {error}",
                    rec.id
                ))
            })?;
        }
    }
    #[cfg(not(unix))]
    let _ = revision;
    Ok(result)
}

fn work(
    file: Option<PathBuf>,
    mut tracking: Tracking,
    asked: &Receiver<Ask>,
    tell: &crate::wake::Sender<Answer>,
) {
    let mut cache = Cache::new();
    let pulling = live::Pulling::default();
    let mut projects: Vec<Project> = Vec::new();
    let mut read_at: Option<Instant> = None;
    let mut signed: Option<Sign> = None;
    let mut settings = file.as_deref().and_then(stamp);
    let mut force = true;
    loop {
        // The first read goes at once; after it, the thread waits for an ask or its look.
        if !force {
            match asked.recv_timeout(LOOK_EVERY) {
                Ok(Ask::Read(asked)) => {
                    tracking = asked;
                    force = true;
                }
                Ok(Ask::BriefAction(root, recommendations, action, revision)) => {
                    let result =
                        apply_recommendations(&root, &recommendations, action, revision.as_deref())
                            .map_err(|error| error.to_string());
                    if tell.send(Answer::BriefAction(root, result)).is_err() {
                        return;
                    }
                    force = true;
                }
                Ok(Ask::Drift(tracked, since)) => {
                    let known = projects.iter().find(|p| p.root == tracked.folder).cloned();
                    let project =
                        known.unwrap_or_else(|| cached_project(&mut cache, &tracked, now_ms()));
                    let drift = model::drift(&project, since);
                    if tell
                        .send(Answer::Drift(tracked.folder, since, drift))
                        .is_err()
                    {
                        return;
                    }
                    continue;
                }
                Ok(Ask::Picture(path, cell, size)) => {
                    // Decoded here, as a PDF's first page may take a while to draw.
                    let figure = crate::rendered::thumbnail(&path, cell, size);
                    if tell.send(Answer::Picture(path, figure)).is_err() {
                        return;
                    }
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        // Another window, or `cellix compass track`, may have changed what's tracked.
        if let Some(file) = &file {
            let now = stamp(file);
            if now != settings {
                settings = now;
                tracking = Tracking::from_settings(file);
                force = true;
            }
        }
        let sign = sign_of(&tracking);
        let due = read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if due {
            // Runs training elsewhere are copied here on threads of their own, and the next
            // read finds what came.
            pulling.start(
                tracking
                    .tracked
                    .iter()
                    .filter(|t| t.kind == Kind::Research)
                    .map(|t| t.folder.clone()),
            );
        }
        if !force && !due && signed.as_ref() == Some(&sign) {
            continue;
        }
        signed = Some(sign);
        read_at = Some(Instant::now());
        let now = now_ms();
        let read: Vec<Project> = tracking
            .tracked
            .iter()
            .map(|t| cached_project(&mut cache, t, now))
            .collect();
        if force || read != projects {
            projects = read.clone();
            if tell.send(Answer::Read(tracking.clone(), read)).is_err() {
                return;
            }
        }
        force = false;
    }
}

pub struct Preview {
    pub scope: Tracked,
    pub report: Option<LocalBrief>,
    pub error: Option<String>,
    pending: Option<Receiver<Result<LocalBrief, String>>>,
}

impl Preview {
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    fn poll(&mut self) -> bool {
        let Some(pending) = &self.pending else {
            return false;
        };
        match pending.try_recv() {
            Ok(Ok(report)) => self.report = Some(report),
            Ok(Err(message)) => self.error = Some(message),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("The workspace reader stopped.".into())
            }
            Err(mpsc::TryRecvError::Empty) => return false,
        }
        self.pending = None;
        true
    }
}

/// How long a project's evidence stands still before the Default agent is asked to bring its
/// summary up to date by itself: runs often end, and releases ship, a few at a time, and one
/// summary after them all is what's wanted.
pub const SUMMARY_QUIET: u64 = 5 * 60_000;

/// A window's Compass: what's tracked, the projects as last read, and plans compared.
#[derive(Default)]
pub struct Compass {
    pub tracking: Tracking,
    /// The project each folder asked about belongs to, by `project_folder`: found once, as
    /// it asks git, and `tracked` is asked while drawing.
    folders: std::cell::RefCell<HashMap<PathBuf, PathBuf>>,
    pub preview: Option<Preview>,
    /// In the order they're tracked; empty until the thread's first read comes.
    pub projects: Vec<Project>,
    /// Whether the projects are a read of what's tracked now.
    pub fresh: bool,
    /// When the latest worker read reached the window, including manual refreshes.
    pub last_read: Option<u64>,
    pub brief_busy: Option<PathBuf>,
    pub brief_reply: Option<(PathBuf, Result<Vec<String>, String>)>,
    pub briefs: HashMap<PathBuf, model::brief::Brief>,
    pub current_syntheses: HashSet<PathBuf>,
    /// The agent that would write a Brief's summary, by name: None where none is installed,
    /// and the Brief then says a summary needs one.
    pub summary_agent: Option<String>,
    /// The project whose summary an agent is writing now.
    pub writing_summary: Option<PathBuf>,
    /// The question an agent is answering for Ask Compass now, by its id.
    pub answering: Option<String>,
    /// How many summaries a day the Default agent may write by itself (Settings' Compass
    /// summaries): none when it's off, the default.
    pub summaries_a_day: usize,
    /// The evidence a summary was last found behind, by project and revision, and since when
    /// it has stood still (None once it was settled whether to ask): a summary is asked for
    /// by itself only once the evidence has been quiet for `summary_quiet`.
    pub watch: Option<(PathBuf, String, Option<u64>)>,
    /// How long the evidence stands still before a summary is asked for by itself, in
    /// milliseconds: `SUMMARY_QUIET` unless a test says otherwise.
    pub summary_quiet: Option<u64>,
    /// Plans compared, by project and point, as they come.
    pub drifts: HashMap<(PathBuf, Since), Option<Drift>>,
    asked: HashSet<(PathBuf, Since)>,
    /// A research paper's figures, read small for its page, by path: None where it couldn't
    /// be read. Each is asked for once, with the size of a cell it was asked at.
    pub pictures: HashMap<PathBuf, Option<crate::rendered::Figure>>,
    pictured: HashSet<(PathBuf, (u32, u32))>,
    /// Notes the person answered here, by id (yes or no), shown so at once and over any read
    /// that hasn't caught up with the log.
    answered: HashMap<String, bool>,
    /// Catch-ups this window followed to their end, by id, as they ended: laid over any read
    /// that hasn't caught up with the log, as answers are, so one isn't shown running again.
    ended: HashMap<String, model::CatchUp>,
    /// A catch-up this window started, while its agent works.
    pub running: Option<Running>,
    worker: Option<Worker>,
    /// The first read, started at the first poll, once the loop can be woken by it.
    pending: bool,
    /// The settings file, outside tests: tests keep what's tracked to themselves.
    file: Option<PathBuf>,
}

/// What this window's Compass read and is doing, as the views ask for it; the same answers a
/// state window has from its replica.
impl cellix_components::compass::Source for Compass {
    fn projects(&self) -> &[Project] {
        &self.projects
    }

    fn tracked_folders(&self) -> &[Tracked] {
        &self.tracking.tracked
    }

    fn tracked(&self, folder: &Path) -> Option<&Tracked> {
        Compass::tracked(self, folder)
    }

    fn fresh(&self) -> bool {
        self.fresh
    }

    fn last_read(&self) -> Option<u64> {
        self.last_read
    }

    fn seen(&self, folder: &Path) -> Option<u64> {
        self.tracking.seen(folder)
    }

    fn brief_busy(&self) -> Option<&Path> {
        self.brief_busy.as_deref()
    }

    fn brief(&self, root: &Path) -> Option<&model::brief::Brief> {
        self.briefs.get(root)
    }

    fn current_synthesis(&self, root: &Path) -> bool {
        self.current_syntheses.contains(root)
    }

    fn summary_agent(&self) -> Option<&str> {
        self.summary_agent.as_deref()
    }

    fn writing_summary(&self) -> Option<&Path> {
        self.writing_summary.as_deref()
    }

    fn answering(&self) -> Option<&str> {
        self.answering.as_deref()
    }

    fn summaries_a_day(&self) -> usize {
        self.summaries_a_day
    }

    fn drift(&self, root: &Path, since: Since) -> Option<Option<&Drift>> {
        self.drifts
            .get(&(root.to_path_buf(), since))
            .map(Option::as_ref)
    }

    fn picture(&self, path: &Path) -> Option<cellix_components::compass::Picture<'_>> {
        let figure = self.pictures.get(path)?.as_ref()?;
        Some(cellix_components::compass::Picture {
            bitmap: &figure.bitmap,
            width: figure.width,
            height: figure.height,
        })
    }

    fn running(&self) -> Option<&Running> {
        self.running.as_ref()
    }

    fn preview(&self, root: &Path) -> Option<cellix_components::compass::Previewed<'_>> {
        self.preview_for(root)
            .map(|p| cellix_components::compass::Previewed {
                report: p.report.as_ref(),
                error: p.error.as_deref(),
                loading: p.loading(),
            })
    }

    fn project(&self, root: &Path) -> Option<&Project> {
        Compass::project(self, root)
    }

    fn needs_count(&self) -> usize {
        Compass::needs_count(self)
    }
}

impl Compass {
    /// What a state window is sent of this Compass (1.32): what it read and is doing, with
    /// the tracked project of each of the window's `folders`, found here where they are.
    /// Kept in an order of its own, so the same Compass is always sent the same.
    pub fn shown(&self, folders: &[&Path]) -> model::Shown {
        let mut briefs: Vec<_> = (self.briefs.iter())
            .map(|(root, brief)| (root.clone(), brief.clone()))
            .collect();
        briefs.sort_by(|a, b| a.0.cmp(&b.0));
        let mut current_syntheses: Vec<_> = self.current_syntheses.iter().cloned().collect();
        current_syntheses.sort();
        let mut drifts: Vec<_> = (self.drifts.iter())
            .map(|(at, found)| (at.clone(), found.clone()))
            .collect();
        drifts.sort_by(|a, b| {
            let since = |s: &Since| match s {
                Since::Start => 0,
                Since::Time(at) => at + 1,
            };
            (&a.0.0, since(&a.0.1)).cmp(&(&b.0.0, since(&b.0.1)))
        });
        model::Shown {
            chart_too_large: false,
            histories: Vec::new(),
            too_large: false,
            projects: self.projects.clone(),
            tracked: self.tracking.tracked.clone(),
            folders: folders
                .iter()
                .map(|f| (f.to_path_buf(), self.tracked(f).cloned()))
                .collect(),
            fresh: self.fresh,
            last_read: self.last_read,
            brief_busy: self.brief_busy.clone(),
            briefs,
            current_syntheses,
            summary_agent: self.summary_agent.clone(),
            writing_summary: self.writing_summary.clone(),
            answering: self.answering.clone(),
            summaries_a_day: self.summaries_a_day,
            drifts,
            running: self.running.clone(),
            preview: self.preview.as_ref().map(|p| model::Preview {
                folder: p.scope.folder.clone(),
                report: p.report.clone(),
                error: p.error.clone(),
                loading: p.loading(),
            }),
            seen: (self.tracking.tracked.iter())
                .filter_map(|t| Some((t.folder.clone(), self.tracking.seen(&t.folder)?)))
                .collect(),
            // Who Give gives to is the window's, which the app adds (`state_givers`).
            give: None,
            // A window's figures are decoded for its own cell, which its link adds.
            pictures: Vec::new(),
        }
    }

    /// What a state window holds of this Compass: what it's sent, and the figures' pixels.
    pub fn replica(&self, folders: &[&Path]) -> cellix_components::compass::Replica {
        cellix_components::compass::Replica {
            revision: 0,
            shown: self.shown(folders),
            pictures: (self.pictures.iter())
                .filter_map(|(path, figure)| {
                    let figure = figure.as_ref()?;
                    Some((
                        path.clone(),
                        (figure.bitmap.clone(), figure.width, figure.height),
                    ))
                })
                .collect(),
        }
    }
}

impl Compass {
    /// What the person tracks, and a thread reading it when there's anything.
    pub fn load() -> Self {
        let file = if cfg!(test) {
            None
        } else {
            Settings::user_file()
        };
        let tracking = file
            .as_deref()
            .map_or_else(Tracking::default, Tracking::from_settings);
        Self {
            pending: !tracking.tracked.is_empty(),
            tracking,
            file,
            ..Self::default()
        }
    }

    // A different workspace may have added the first tracked folder,
    // before this editor has even started its Compass reader.
    pub(crate) fn refresh_tracking(&mut self) {
        if let Some(file) = &self.file {
            let latest = Tracking::from_settings(file);
            if latest.tracked != self.tracking.tracked {
                self.projects.clear();
                self.fresh = false;
            }
            self.tracking = latest;
        }
    }

    pub fn preview_brief(&mut self, scope: Tracked) -> io::Result<()> {
        if let Some(active) = self.preview.as_ref().filter(|p| p.loading()) {
            return if active.scope == scope {
                Ok(())
            } else {
                Err(io::Error::other(
                    "Compass is reading the previous preview. Try again when it finishes.",
                ))
            };
        }
        let (send, receive) = crate::wake::channel();
        let wanted = scope.clone();
        std::thread::Builder::new()
            .name("compass-preview".into())
            .spawn(move || {
                let result = if wanted.folder.is_dir() {
                    let checked = now_ms();
                    let project = model::read(&wanted, checked);
                    let brief = model::brief::read(&project);
                    let current_synthesis = project.brief_synthesis.as_ref().is_some_and(|s| {
                        cellix_review::brief_synthesis::current(&brief, &project.root, s)
                    });
                    Ok(LocalBrief {
                        project,
                        brief,
                        checked,
                        current_synthesis,
                    })
                } else {
                    Err("The workspace folder is unavailable.".to_string())
                };
                let _ = send.send(result);
            })?;
        let report = self
            .preview
            .take()
            .filter(|p| p.scope == scope)
            .and_then(|p| p.report);
        self.preview = Some(Preview {
            scope,
            report,
            error: None,
            pending: Some(receive),
        });
        Ok(())
    }

    pub fn preview_for(&self, root: &Path) -> Option<&Preview> {
        self.preview.as_ref().filter(|p| p.scope.folder == root)
    }

    /// Reads again, at once, starting the thread if there isn't one.
    pub fn read(&mut self) {
        self.fresh = false;
        match &self.worker {
            Some(worker) => {
                let _ = worker.asks.send(Ask::Read(self.tracking.clone()));
            }
            None => {
                self.worker = Some(Worker::start(self.file.clone(), self.tracking.clone()));
            }
        }
    }

    pub fn apply_brief(
        &mut self,
        root: PathBuf,
        recs: Vec<model::brief::Recommendation>,
        action: cellix_review::brief_actions::Action,
    ) -> io::Result<()> {
        if self.brief_busy.is_some() {
            return Err(io::Error::other("Compass is updating a recommendation."));
        }
        let revision = self
            .project(&root)
            .and_then(|project| match project.harness.as_ref() {
                Some(model::HarnessReport::Approved { runtime, .. }) => {
                    Some(runtime.revision.clone())
                }
                _ => None,
            });
        let worker = self
            .worker
            .as_ref()
            .ok_or_else(|| io::Error::other("Compass is still loading."))?;
        worker
            .asks
            .send(Ask::BriefAction(root.clone(), recs, action, revision))
            .map_err(|_| io::Error::other("The Compass reader has stopped."))?;
        self.brief_busy = Some(root);
        Ok(())
    }

    /// Takes in what the thread has read. True when something changed.
    pub fn poll(&mut self) -> bool {
        let preview_changed = self.preview.as_mut().is_some_and(Preview::poll);
        // The first read waits for the loop: what the thread hands back before the loop can
        // be woken would wait for its next look.
        if self.pending {
            self.pending = false;
            self.read();
        }
        let Some(worker) = &self.worker else {
            return preview_changed;
        };
        let answers: Vec<Answer> = worker.answers.try_iter().collect();
        let mut changed = preview_changed;
        for answer in answers {
            match answer {
                Answer::Read(tracking, projects) => {
                    // A read of what was tracked before a change here is stale: the one
                    // asked for after it is on its way. What's been looked at isn't what's
                    // tracked, so the seen times don't count for the guard. With a
                    // settings file, another window's newer looks are news: each project
                    // keeps the later of the two. Without one, this window's looks are
                    // the only record.
                    let same = tracking.tracked == self.tracking.tracked;
                    if self.file.is_some() || same {
                        let seen = merge_seen(
                            &self.tracking.seen,
                            &tracking.seen,
                            &tracking.tracked,
                            self.file.is_some(),
                        );
                        self.tracking = tracking;
                        self.tracking.seen = seen;
                        self.projects = projects;
                        self.fresh = true;
                        // A plan compared before is compared again when next shown.
                        self.asked.clear();
                        self.keep_answers();
                        self.last_read = Some(now_ms());
                        self.current_syntheses.clear();
                        self.briefs = self
                            .projects
                            .iter()
                            .map(|p| {
                                let brief = model::brief::read(p);
                                if p.brief_synthesis.as_ref().is_some_and(|s| {
                                    cellix_review::brief_synthesis::current(&brief, &p.root, s)
                                }) {
                                    self.current_syntheses.insert(p.root.clone());
                                }
                                (p.root.clone(), brief)
                            })
                            .collect();
                    }
                }
                Answer::BriefAction(root, result) => {
                    self.brief_busy = None;
                    self.brief_reply = Some((root, result));
                }
                Answer::Drift(root, since, drift) => {
                    self.drifts.insert((root, since), drift);
                }
                Answer::Picture(path, figure) => {
                    self.pictures.insert(path, figure);
                }
            }
            changed = true;
        }
        changed
    }

    /// Keeps what's tracked in the settings file, and reads it.
    /// Tracks a workspace, as its repository's root.
    pub fn track(&mut self, folder: &Path, kind: Kind) -> io::Result<PathBuf> {
        let root = project_folder(folder);
        self.tracking.track(Tracked::new(root.clone(), kind));
        // Tracked from here, the person has seen it as it is now.
        self.tracking.look(&root, now_ms());
        if let Some(file) = &self.file {
            edit_file(file, |latest| {
                latest.track(Tracked::new(root.clone(), kind));
                latest.look(&root, now_ms());
            })?;
        }
        self.read();
        Ok(root)
    }

    /// Stops tracking the project a workspace is in. False if it wasn't tracked.
    pub fn untrack(&mut self, folder: &Path) -> io::Result<bool> {
        let Some(root) = self.tracked(folder).map(|t| t.folder.clone()) else {
            return Ok(false);
        };
        self.tracking.untrack(&root);
        self.projects.retain(|p| p.root != root);
        if let Some(file) = &self.file {
            edit_file(file, |latest| {
                latest.untrack(&root);
            })?;
        }
        self.read();
        Ok(true)
    }

    /// Shows a note answered at once: confirmed, it's on the record; dismissed, it's gone.
    /// Either way it no longer needs the person, as the next read of the log will say.
    pub fn answered(&mut self, id: &str, yes: bool) {
        self.answered.insert(id.to_string(), yes);
        self.keep_answers();
    }

    /// The same for many notes at once: a catch-up's, recorded or dismissed together.
    pub fn answered_all(&mut self, ids: &[String], yes: bool) {
        for id in ids {
            self.answered.insert(id.clone(), yes);
        }
        self.keep_answers();
    }

    /// Shows a catch-up as ended here, at once and over any read from before its end.
    pub fn catch_up_ended(&mut self, run: model::CatchUp) {
        self.ended.insert(run.id.clone(), run);
        self.keep_answers();
    }

    /// Lays the answers given here over what was read, and forgets each once a read has it.
    fn keep_answers(&mut self) {
        let projects = &self.projects;
        let read_end = |id: &str| {
            projects
                .iter()
                .flat_map(|p| &p.catch_ups.runs)
                .any(|r| r.id == id && r.end.is_some())
        };
        self.ended.retain(|id, _| !read_end(id));
        for project in &mut self.projects {
            for run in &mut project.catch_ups.runs {
                if let Some(ended) = self.ended.get(&run.id) {
                    run.end = ended.end;
                    run.ended = ended.ended;
                    run.detail = ended.detail.clone();
                    run.left = run.left.max(ended.left);
                }
            }
        }
        let waiting =
            |project: &Project, id: &str| project.events.iter().any(|e| e.id == id && !e.confirmed);
        let projects = &self.projects;
        self.answered
            .retain(|id, _| projects.iter().any(|p| waiting(p, id)));
        for project in &mut self.projects {
            let before = project.needs_you.len();
            for (id, yes) in &self.answered {
                project.needs_you.retain(|need| need.id != *id);
                if *yes {
                    for event in project.events.iter_mut().filter(|e| e.id == *id) {
                        event.confirmed = true;
                    }
                } else {
                    project.events.retain(|e| e.id != *id);
                }
            }
            // A catch-up's notes wait as one: its count goes down, and it's gone with the last.
            model::recount_catch_ups(project);
            if before > 0 && project.needs_you.is_empty() && project.status == Status::NeedsYou {
                project.status = model::status_of(false, &[], project.last_commit, now_ms());
            }
        }
    }

    /// Changes whether a tracked project is a product or research.
    pub fn set_kind(&mut self, root: &Path, kind: Kind) -> io::Result<()> {
        if let Some(tracked) = self.tracking.tracked.iter_mut().find(|t| t.folder == root) {
            tracked.kind = kind;
        }
        if let Some(file) = &self.file {
            edit_file(file, |latest| {
                if let Some(tracked) = latest.tracked.iter_mut().find(|t| t.folder == root) {
                    tracked.kind = kind;
                }
            })?;
        }
        self.read();
        Ok(())
    }

    /// Notes the person looked at these projects now.
    pub fn look(&mut self, roots: &[PathBuf]) -> io::Result<()> {
        let now = now_ms();
        // The look lands in the latest shared record, and only for folders it still
        // tracks: a window acting on older memory neither writes another window's
        // newer looks away nor looks at a folder someone untracked.
        if let Some(file) = &self.file {
            edit_file(file, |latest| {
                for root in roots {
                    if latest.tracked.iter().any(|t| t.folder == *root) {
                        latest.look(root, now);
                    }
                }
            })?;
        }
        for root in roots {
            if self.tracking.tracked.iter().any(|t| t.folder == *root) {
                self.tracking.look(root, now);
            }
        }
        Ok(())
    }

    /// The tracked project a workspace is, or is in.
    pub fn tracked(&self, folder: &Path) -> Option<&Tracked> {
        self.tracking.find(folder).or_else(|| {
            let project = self
                .folders
                .borrow_mut()
                .entry(folder.to_path_buf())
                .or_insert_with(|| project_folder(folder))
                .clone();
            self.tracking.find(&project)
        })
    }

    /// The project a workspace is, as last read.
    pub fn project_of(&self, folder: &Path) -> Option<&Project> {
        let tracked = self.tracked(folder)?;
        self.projects.iter().find(|p| p.root == tracked.folder)
    }

    /// The project tracked at `root`, as last read.
    pub fn project(&self, root: &Path) -> Option<&Project> {
        self.projects.iter().find(|p| p.root == root)
    }

    /// How many things need the person across every tracked project.
    pub fn needs_count(&self) -> usize {
        self.projects.iter().map(|p| p.needs_shown().len()).sum()
    }

    /// What needs the person across every tracked project, as rows of the list every count
    /// of what waits reads: the bell, the Notifications tab and the Needs you chip count these
    /// with the agents' asks. The bar said "3 need you" beside a bell with no count, and
    /// Notifications, "what needs you first", didn't list them (the release review of 0.36.0).
    /// `here` is the workspace the list is read from.
    pub fn listed(&self, here: &Path) -> Vec<crate::inbox::Listed> {
        let now = (Instant::now(), now_ms());
        // Its own folder, or the tracked one it's in: no git asked, as it's read every frame.
        let found = self.tracking.find(here).map(|t| t.folder.as_path());
        let mut rows = Vec::new();
        for project in &self.projects {
            for need in project.needs_shown() {
                let ago = Duration::from_millis(now.1.saturating_sub(need.at));
                rows.push(crate::inbox::Listed {
                    root: project.root.clone(),
                    place: project.name.clone(),
                    here: here == project.root || found == Some(project.root.as_path()),
                    answerable: false,
                    asked: Default::default(),
                    item: crate::inbox::Waiting {
                        occurrence: 0,
                        kind: crate::inbox::Kind::Compass,
                        key: format!("compass:{}:{}", project.root.display(), need.id),
                        title: need.title.clone(),
                        // What kind it is, where it's answered: "Compass" alone said again
                        // what the mark says (the review of these rows).
                        detail: match need.kind {
                            model::NeedKind::Decide => "An open decision, in Compass",
                            model::NeedKind::Confirm => "A note to confirm, in Compass",
                            model::NeedKind::Review => "Notes to review, in Compass",
                        }
                        .to_string(),
                        since: now.0.checked_sub(ago).unwrap_or(now.0),
                        target: crate::inbox::Target::Compass,
                    },
                });
            }
        }
        rows
    }

    /// Asks for a figure's picture, once for each size of cell, read off this thread.
    pub fn picture(&mut self, path: &Path, cell: (u32, u32), size: (f32, f32)) {
        let key = (path.to_path_buf(), cell);
        if self.pictured.contains(&key) {
            return;
        }
        if let Some(worker) = &self.worker {
            let _ = worker
                .asks
                .send(Ask::Picture(path.to_path_buf(), cell, size));
            self.pictured.insert(key);
        }
    }

    /// A plan compared, asking for it when it hasn't been: None while it's on its way.
    pub fn drift(&mut self, root: &Path, since: Since) -> Option<Option<&Drift>> {
        let key = (root.to_path_buf(), since);
        if !self.asked.contains(&key) {
            let tracked = self.tracking.tracked.iter().find(|t| t.folder == root);
            if let (Some(tracked), Some(worker)) = (tracked, &self.worker) {
                let _ = worker.asks.send(Ask::Drift(tracked.clone(), since));
                self.asked.insert(key.clone());
            }
        }
        self.drifts.get(&key).map(Option::as_ref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_review::compass::{Kind, Tracked};

    /// Two windows sharing a settings file keep each project's later look: one window's
    /// stale map never writes the other's newer timestamp away; without the file, the
    /// window's own looks are the only record.
    #[test]
    fn seen_times_are_reconciled_between_windows() {
        let local = std::collections::BTreeMap::from([
            ("atlas".to_string(), 100),
            ("harbor".to_string(), 40),
        ]);
        let incoming = std::collections::BTreeMap::from([
            ("atlas".to_string(), 80),
            ("harbor".to_string(), 200),
            ("lumen".to_string(), 300),
        ]);
        let tracked = |folders: &[&str]| {
            folders
                .iter()
                .map(|folder| Tracked {
                    folder: (*folder).into(),
                    kind: Kind::Product,
                    finished: false,
                })
                .collect::<Vec<_>>()
        };
        let shared = merge_seen(&local, &incoming, &tracked(&["atlas", "harbor"])[..], true);
        assert_eq!(
            shared.get("atlas"),
            Some(&100),
            "the local later look stands"
        );
        assert_eq!(
            shared.get("harbor"),
            Some(&200),
            "the other window's later look stands"
        );
        assert_eq!(
            shared.get("lumen"),
            None,
            "a look for an untracked folder doesn't join"
        );
        let own = merge_seen(&local, &incoming, &tracked(&["atlas", "harbor"])[..], false);
        assert_eq!(
            own, local,
            "without a shared file the window's own looks stand"
        );
    }

    /// Two windows sharing a settings file: each look lands in the latest record, so a
    /// Whether a folder is tracked is asked while drawing (the welcome page's Compass step),
    /// so git is asked only the first time for each folder: a git call every frame made a
    /// window slow to answer under load.
    #[test]
    fn a_folders_project_is_asked_of_git_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let atlas = dunce::canonicalize(dir.path()).unwrap().join("atlas");
        std::fs::create_dir_all(atlas.join("src")).unwrap();
        let init = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&atlas)
            .status()
            .unwrap();
        assert!(init.success());
        let mut compass = Compass {
            file: Some(file.clone()),
            tracking: Tracking::from_settings(&file),
            ..Compass::default()
        };
        compass.track(&atlas, Kind::Product).unwrap();
        let src = atlas.join("src");
        assert!(compass.tracked(&src).is_some(), "found through git");
        // Without git's answer now, the folder is still known: it wasn't asked again.
        std::fs::remove_dir_all(atlas.join(".git")).unwrap();
        assert!(compass.tracked(&src).is_some(), "as found the first time");
    }

    /// stale window writing later never takes the other's newer look away, and an
    /// untrack is never undone by a stale seen entry.
    #[test]
    fn edits_land_in_the_latest_shared_record() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let atlas: PathBuf = dir.path().join("atlas");
        let harbor: PathBuf = dir.path().join("harbor");
        let mut first = Compass {
            file: Some(file.clone()),
            tracking: Tracking::from_settings(&file),
            ..Compass::default()
        };
        first.track(&atlas, Kind::Product).unwrap();
        // The second window loads the file; the first looks after that.
        let mut second = Compass {
            file: Some(file.clone()),
            tracking: Tracking::from_settings(&file),
            ..Compass::default()
        };
        first.look(std::slice::from_ref(&atlas)).unwrap();
        // The second, on its older memory, tracks its project: the first's newer look
        // must survive the write.
        second.track(&harbor, Kind::Product).unwrap();
        let saved = Tracking::from_settings(&file);
        assert!(
            saved.seen(&atlas).is_some(),
            "the first window's look survives the second's track"
        );
        assert!(
            saved.tracked.iter().any(|t| t.folder == harbor),
            "the second window's track lands"
        );
        // The first, on its older memory, untracks its project.
        first.untrack(&atlas).unwrap();
        let saved = Tracking::from_settings(&file);
        assert!(!saved.tracked.iter().any(|t| t.folder == atlas));
        assert_eq!(saved.seen(&atlas), None);
        // The second, still holding atlas in memory, looks at it: the look must not
        // bring the untracked folder back.
        second.look(std::slice::from_ref(&atlas)).unwrap();
        let saved = Tracking::from_settings(&file);
        assert!(!saved.tracked.iter().any(|t| t.folder == atlas));
        assert_eq!(
            saved.seen(&atlas),
            None,
            "a look never re-adds an untracked folder"
        );
        // Nor does a stale read's merge.
        let merged = merge_seen(&second.tracking.seen, &saved.seen, &saved.tracked, true);
        assert_eq!(merged.get(&atlas.display().to_string()), None);
    }

    /// A CLI listing that read its snapshot before a window untracked a project: the
    /// listing's looks land in the latest record, so the untracked project stays gone.
    #[test]
    fn a_listings_looks_never_bring_back_an_untracked_project() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let atlas: PathBuf = dir.path().join("atlas");
        let mut first = Compass {
            file: Some(file.clone()),
            tracking: Tracking::from_settings(&file),
            ..Compass::default()
        };
        first.track(&atlas, Kind::Product).unwrap();
        // The CLI lists the projects, reading its snapshot; the window then untracks.
        let snapshot = Tracking::from_settings(&file);
        let roots: Vec<PathBuf> = snapshot.tracked.iter().map(|t| t.folder.clone()).collect();
        first.untrack(&atlas).unwrap();
        // The listing finishes and records the person's looks: its stale roots include
        // the untracked project, and the look must not bring it back.
        look_in(&file, &roots).unwrap();
        let saved = Tracking::from_settings(&file);
        assert!(!saved.tracked.iter().any(|t| t.folder == atlas));
        assert_eq!(saved.seen(&atlas), None);
    }

    /// A writer paused mid-transaction keeps the lock however long it pauses: the next
    /// writer stays out past any timeout, and both writes land once it lets go.
    #[test]
    fn a_paused_writer_stays_exclusive_beyond_any_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        let (owns, owns_rx) = std::sync::mpsc::channel::<()>();
        let (release, release_rx) = std::sync::mpsc::channel::<()>();
        let file_for_holder = file.clone();
        let holder = std::thread::spawn(move || {
            crate::integrations::with_settings_lock(&file_for_holder, || {
                owns.send(()).unwrap();
                release_rx.recv().unwrap();
                let mut settings =
                    crate::integrations::read_settings(&file_for_holder).unwrap_or_default();
                settings.insert("first".to_string(), serde_json::json!("one"));
                crate::integrations::write_settings_raw(&file_for_holder, &settings)
            })
        });
        owns_rx.recv().unwrap();
        let file_for_second = file.clone();
        let second = std::thread::spawn(move || {
            crate::integrations::with_settings_lock(&file_for_second, || {
                let mut settings =
                    crate::integrations::read_settings(&file_for_second).unwrap_or_default();
                settings.insert("second".to_string(), serde_json::json!("two"));
                crate::integrations::write_settings_raw(&file_for_second, &settings)
            })
        });
        // Well past the old five-second timeout, the holder still owns the lock and
        // the contender is still out.
        std::thread::sleep(std::time::Duration::from_secs(6));
        let settings = crate::integrations::read_settings(&file).unwrap_or_default();
        assert!(
            settings.get("first").is_none(),
            "the holder still owns the lock: {settings:?}"
        );
        assert!(
            settings.get("second").is_none(),
            "the contender never entered: {settings:?}"
        );
        release.send(()).unwrap();
        holder.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        let settings = crate::integrations::read_settings(&file).unwrap();
        assert_eq!(
            settings.get("first").and_then(serde_json::Value::as_str),
            Some("one")
        );
        assert_eq!(
            settings.get("second").and_then(serde_json::Value::as_str),
            Some("two")
        );
    }

    /// A writer that exits mid-transaction releases the lock with its process: the next
    /// writer proceeds at once.
    #[test]
    fn a_writer_that_exits_releases_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let exe = std::env::current_exe().unwrap();
        let child = std::process::Command::new(&exe)
            .arg("compass::tests::lock_helper_exits")
            .arg("--exact")
            .env("LOCK_HELPER", &file)
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stderr)
        );
        // The same sibling remains, and its lock is free at once: the child's died
        // with it, and nothing removed the file.
        // Opened without creating: the sibling must still be there, and its lock
        // must be free at once — a missing file can't be silently recreated into a
        // pass.
        let sibling = std::fs::OpenOptions::new()
            .write(true)
            .open(file.with_extension("lock"))
            .unwrap();
        assert!(
            sibling.try_lock().is_ok(),
            "the sibling's lock is free at once after the child exits"
        );
        let _ = sibling.unlock();
        crate::integrations::with_settings_lock(&file, || {
            let mut settings = crate::integrations::read_settings(&file).unwrap_or_default();
            settings.insert("after".to_string(), serde_json::json!("the exit"));
            crate::integrations::write_settings_raw(&file, &settings)
        })
        .unwrap();
        let settings = crate::integrations::read_settings(&file).unwrap();
        assert_eq!(
            settings.get("after").and_then(serde_json::Value::as_str),
            Some("the exit")
        );
    }

    /// The child of `a_writer_that_exits_releases_the_lock`: it locks the given file
    /// with the production helper and exits from inside its write closure.
    #[test]
    fn lock_helper_exits() {
        let Some(file) = std::env::var_os("LOCK_HELPER") else {
            return;
        };
        let file = std::path::PathBuf::from(file);
        // The production helper itself, exited from inside its write closure: the
        // operating system releases the lock as the process ends. A failure to take
        // the lock is a failure of the test, never a silent pass.
        let taken: std::io::Result<()> = crate::integrations::with_settings_lock(&file, || {
            std::process::exit(0);
        });
        match taken {
            Ok(_) => std::process::exit(0),
            Err(_) => std::process::exit(1),
        }
    }

    /// Overlapping writers on one settings file: the lock serializes the reads and
    /// writes, so the record stays whole and nothing is lost.
    #[test]
    fn overlapping_writers_keep_the_record_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let atlas: PathBuf = dir.path().join("atlas");
        let mut first = Compass {
            file: Some(file.clone()),
            tracking: Tracking::from_settings(&file),
            ..Compass::default()
        };
        first.track(&atlas, Kind::Product).unwrap();
        let mut writers: Vec<std::thread::JoinHandle<()>> = Vec::new();
        for _ in 0..4 {
            let file = file.clone();
            let atlas = atlas.clone();
            writers.push(std::thread::spawn(move || {
                let mut window = Compass {
                    file: Some(file.clone()),
                    tracking: Tracking::from_settings(&file),
                    ..Compass::default()
                };
                for _ in 0..10 {
                    window.look(std::slice::from_ref(&atlas)).unwrap();
                }
            }));
        }
        for writer in writers {
            writer.join().unwrap();
        }
        let saved = Tracking::from_settings(&file);
        assert!(
            saved.tracked.iter().any(|t| t.folder == atlas),
            "the tracked list stays whole"
        );
        assert!(saved.seen(&atlas).is_some(), "the looks land");
    }

    /// Tracking is kept under `compass` in the settings file, beside the person's other
    /// picks, and read back as it was saved.
    #[test]
    fn tracking_is_kept_beside_the_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cellix/settings.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"keymap":"vim"}"#).unwrap();
        let mut tracking = Tracking::default();
        tracking.track(Tracked::new("/work/paper", Kind::Research));
        tracking.look(Path::new("/work/paper"), 42);
        save_in(&file, &tracking).unwrap();
        assert_eq!(Tracking::from_settings(&file), tracking);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"keymap\": \"vim\""), "{text}");
    }

    #[test]
    fn the_guide_is_the_skills_compass_section() {
        let guide = guide();
        assert!(guide.starts_with(GUIDE_HEADING), "{guide}");
        assert!(guide.contains("cellix compass note"), "{guide}");
        assert!(guide.contains("runs/reference.json"), "{guide}");
        assert!(guide.contains("--kind paper"), "{guide}");
        assert!(!guide.contains("\n## Clean up"), "{guide}");
    }

    /// What an agent catching a project up is told is the skill's "Catching up", from its
    /// first step, which `cellix compass --skill` carries too: what to read, what to note and
    /// what not, how few, in what order, with each note's day and source, and a summary to
    /// end. Again after a catch-up, only what came after it.
    #[test]
    fn the_catch_up_prompt_is_the_skills_catching_up() {
        assert!(guide().contains(CATCH_UP_HEADING), "{}", guide());
        let prompt = catch_up_prompt(None);
        assert!(prompt.starts_with("Catch Compass up on this project's history"));
        for words in [
            "1. Read the history",
            "git log --reverse",
            "%n%b",
            "git tag -l",
            "CHANGELOG.md",
            "git log -p --follow",
            "Leave out releases, progress, tests",
            "about 20 at most",
            "oldest first",
            "--at",
            "--from",
            "never in the sentence",
            "cellix compass note --kind dropped",
            "The project's plan, which Compass's \"Plan then and now\" reads",
            "docs/PRODUCT-PLAN.md",
            "the approaches chosen and dropped",
            "In a research project",
            "runs/reference.json",
            "6. In a research project, the results stand here too",
            "7. Last, write where the project stands for the Brief",
            "cellix compass brief prompt",
        ] {
            assert!(prompt.contains(words), "{words:?} not in:\n{prompt}");
        }
        assert!(!prompt.contains("## Clean up"), "{prompt}");
        assert!(!prompt.contains("When the person asks you"), "{prompt}");
        assert!(!prompt.contains("--since"), "{prompt}");
        let again = catch_up_prompt(Some("2026-11-20"));
        assert!(
            again.contains("Compass was caught up on 2026-11-20"),
            "{again}"
        );
        assert!(again.contains("git log --since=2026-11-20"), "{again}");
    }

    /// What a literature scout is told is the skill's "Scouting the literature", from its
    /// first step: where the project stands, read the papers' tables, rows only on the same
    /// dataset and protocol with their source, suggestions tied to a row, and no runs started.
    #[test]
    fn the_scout_prompt_is_the_skills_scouting_the_literature() {
        let prompt = scout_prompt();
        assert!(prompt.starts_with("Scout the literature for this research project"));
        for words in [
            "1. Read where the project stands",
            "cellix compass --json",
            "arXiv, Semantic Scholar",
            "Read the tables themselves",
            "runs/reference.json",
            "same dataset under the same evaluation protocol",
            "\"added\": \"<today>\"",
            "runs/suggestions.json",
            "\"row\": \"HSTU\"",
            "Don't write numbers in the suggestion",
            "Don't start any runs",
        ] {
            assert!(prompt.contains(words), "{words:?} not in:\n{prompt}");
        }
        assert!(!prompt.contains("## Clean up"), "{prompt}");
        assert!(!prompt.contains("Catch Compass up"), "{prompt}");
        assert!(!catch_up_prompt(None).contains("Scouting"));
    }
}
