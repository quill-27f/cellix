//! A research project's standing against what it planned and what it competes with, read
//! only from its files: the targets it set (`runs/targets.json`), the published and production
//! rows (`runs/reference.json`), its runs (`runs/*/results.json`) and the literature scout's
//! suggestions (`runs/suggestions.json`). Every comparison is under one dataset and one
//! evaluation protocol, named the same way in both rows; anything else is left out and said
//! so. Published numbers, production numbers and the project's own runs stay apart, and what a
//! paper reports is never shown as what a run here measured.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Reference, Research, Run, RunStatus, lower_is_better, time_of};

/// What the project plans each metric to reach.
pub const TARGETS: &str = "runs/targets.json";
/// What the literature scout found worth trying, with the papers it read.
pub const SUGGESTIONS: &str = "runs/suggestions.json";
/// Seeds a result needs before the paper check counts it as repeated, unless the targets
/// file says otherwise.
pub const SEEDS: usize = 3;
/// Datasets a result needs to hold on, unless the targets file says otherwise.
pub const DATASETS: usize = 2;
/// The most rows the scoreboard keeps.
const MOST_ROWS: usize = 12;
/// The most of a row's runs its trend keeps, latest last.
const TREND: usize = 24;

/// Where a reference row's numbers come from: a paper, or the system now serving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    #[default]
    Published,
    Production,
}

impl ReferenceKind {
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "published" | "paper" | "literature" => Some(Self::Published),
            "production" | "prod" | "serving" | "live" => Some(Self::Production),
            _ => None,
        }
    }
}

/// What a metric should reach, on a dataset under a protocol.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Target {
    pub metric: String,
    pub dataset: Option<String>,
    pub protocol: Option<String>,
    pub value: f64,
    /// The published row the target was set against, by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    pub why: String,
    /// When it was set.
    pub set: Option<u64>,
    /// The metric that decides, for the paper check.
    pub primary: bool,
}

/// The targets file: the targets, and what the paper check asks for.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Plan {
    pub targets: Vec<Target>,
    pub seeds: usize,
    pub datasets: usize,
}

/// Reads `runs/targets.json`: a list of targets, or `{seeds, datasets, targets}`.
pub fn read_plan(root: &Path) -> Plan {
    let mut plan = Plan {
        targets: Vec::new(),
        seeds: SEEDS,
        datasets: DATASETS,
    };
    let Some(value) = read_json(&root.join(TARGETS)) else {
        return plan;
    };
    use serde_json::Value;
    let rows = match value {
        Value::Array(rows) => rows,
        Value::Object(mut fields) => {
            let count =
                |v: Option<&Value>| v.and_then(Value::as_u64).map(|n| n.clamp(1, 50) as usize);
            plan.seeds = count(fields.get("seeds")).unwrap_or(SEEDS);
            plan.datasets = count(fields.get("datasets")).unwrap_or(DATASETS);
            match fields.remove("targets") {
                Some(Value::Array(rows)) => rows,
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    };
    for row in rows {
        let Value::Object(fields) = row else { continue };
        let text = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                fields
                    .get(*k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            })
        };
        let Some(metric) = text(&["metric"]) else {
            continue;
        };
        let Some(value) = ["value", "target"]
            .iter()
            .find_map(|k| fields.get(*k).and_then(Value::as_f64))
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        plan.targets.push(Target {
            metric,
            dataset: text(&["dataset"]),
            protocol: text(&["evaluation_protocol", "protocol"]),
            value,
            against: text(&["against"]),
            why: text(&["why", "note"]).unwrap_or_default(),
            set: ["set", "date", "at"]
                .iter()
                .find_map(|k| fields.get(*k).and_then(time_of)),
            primary: fields.get("primary").and_then(Value::as_bool) == Some(true),
        });
    }
    plan
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > super::MOST_RESULTS_BYTES {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// How each run training elsewhere was last copied here, by its folder's name: written by
/// the window that pulls it.
pub const LIVE_STATE: &str = ".cellix/compass-remote.json";

/// Where a run's files are copied from, and how the last pull went.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Live {
    /// The host, or the SageMaker job.
    pub from: String,
    /// When it was last asked for.
    pub pulled: Option<u64>,
    /// When its files last came.
    pub copied: Option<u64>,
    /// Why the last pull didn't bring them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The record of pulls, by run folder.
pub fn read_live(root: &Path) -> BTreeMap<String, Live> {
    read_json(&root.join(LIVE_STATE))
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------
// The scoreboard

/// A number on the scoreboard, with the row it's from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mark {
    pub name: String,
    pub value: f64,
    /// The file it's read from.
    pub file: String,
    /// Where it's from in words: a paper's citation, "measured here", "reported".
    pub source: String,
    /// When it finished, was published or measured.
    pub at: Option<u64>,
    /// The run's folder, for a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
}

/// Which bar a verdict is against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bar {
    Target,
    Published,
    Production,
}

impl Bar {
    pub fn words(self) -> &'static str {
        match self {
            Bar::Target => "the target",
            Bar::Published => "the best published result",
            Bar::Production => "production",
        }
    }
}

/// Whether the best run so far is past one bar, and by how much.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Verdict {
    pub bar: Bar,
    pub beats: bool,
    /// How far ahead, in the metric's own units: positive is better, whichever way the
    /// metric goes.
    pub ahead: f64,
    /// One plain sentence.
    pub said: String,
}

/// One metric on one dataset under one protocol.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScoreRow {
    pub metric: String,
    pub dataset: String,
    pub protocol: String,
    pub lower_is_better: bool,
    /// The best of the project's own completed runs.
    pub best: Option<Mark>,
    /// The best number a run still going has so far: never counted as the best.
    pub live: Option<Mark>,
    pub target: Option<Target>,
    pub published: Option<Mark>,
    pub production: Option<Mark>,
    /// Each completed run's number, in the order they finished, the latest last.
    pub trend: Vec<f64>,
    pub verdicts: Vec<Verdict>,
    /// A newer published result than the one planned against: the bar moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar_moved: Option<String>,
}

impl ScoreRow {
    pub fn verdict(&self, bar: Bar) -> Option<&Verdict> {
        self.verdicts.iter().find(|v| v.bar == bar)
    }
}

/// The scoreboard, with what it left out and why.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Scoreboard {
    pub rows: Vec<ScoreRow>,
    /// Plain sentences: rows that couldn't be compared, and why.
    pub notes: Vec<String>,
    /// When the literature scout last checked the published rows.
    pub checked: Option<u64>,
}

/// Roles whose runs are someone else's method, run here: not the project's own best.
const NOT_OURS: [&str; 4] = ["baseline", "reproduced_baseline", "production", "ablation"];

fn trimmed(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// Whether a run is the project's own attempt at the method under study.
pub fn ours(run: &Run) -> bool {
    !run.role
        .as_deref()
        .is_some_and(|role| NOT_OURS.contains(&role.trim()))
        && run.ablation.is_none()
}

/// Whether `a` is better than `b` for this metric.
pub fn better(metric: &str, a: f64, b: f64) -> bool {
    if lower_is_better(metric) {
        a < b
    } else {
        a > b
    }
}

/// How far `a` is ahead of `b`: positive when it's better.
pub fn ahead(metric: &str, a: f64, b: f64) -> f64 {
    if lower_is_better(metric) {
        b - a
    } else {
        a - b
    }
}

fn best_of<'a, T>(metric: &str, rows: impl Iterator<Item = (&'a T, f64)>) -> Option<(&'a T, f64)>
where
    T: 'a,
{
    rows.filter(|(_, v)| v.is_finite())
        .fold(None, |best, (row, v)| match best {
            Some((_, b)) if !better(metric, v, b) => best,
            _ => Some((row, v)),
        })
}

/// A number as the scoreboard says it: four places under one, two under a hundred.
pub fn number(value: f64) -> String {
    let size = value.abs();
    if size == 0.0 {
        "0".into()
    } else if size < 1.0 {
        format!("{value:.4}")
    } else if size < 100.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.0}")
    }
}

fn signed(value: f64) -> String {
    if value >= 0.0 {
        format!("+{}", number(value))
    } else {
        format!("−{}", number(-value))
    }
}

/// Whether a reference row stands under this dataset and protocol.
fn reference_in(row: &Reference, dataset: &str, protocol: &str) -> bool {
    trimmed(&row.dataset) == Some(dataset) && trimmed(&row.evaluation_protocol) == Some(protocol)
}

fn run_in(run: &Run, dataset: &str, protocol: &str) -> bool {
    trimmed(&run.dataset) == Some(dataset) && trimmed(&run.evaluation_protocol) == Some(protocol)
}

fn run_mark(run: &Run, value: f64, source: &str) -> Mark {
    Mark {
        name: run.name.clone(),
        value,
        file: run.file.clone(),
        source: source.into(),
        at: run.finished.or(Some(run.at)),
        run: Some(run.folder.clone()),
    }
}

fn reference_mark(row: &Reference, value: f64) -> Mark {
    Mark {
        name: row.name.clone(),
        value,
        file: super::REFERENCE.into(),
        source: if row.source.trim().is_empty() {
            match row.kind {
                ReferenceKind::Production => "Production, reported".into(),
                ReferenceKind::Published => "Published".into(),
            }
        } else {
            row.source.clone()
        },
        at: row.date.or(row.added),
        run: None,
    }
}

/// The best published row under a dataset and protocol: a paper's, with its source.
fn published_best<'a>(
    research: &'a Research,
    metric: &str,
    dataset: &str,
    protocol: &str,
) -> Option<(&'a Reference, f64)> {
    best_of(
        metric,
        research
            .reference
            .iter()
            .filter(|r| r.kind == ReferenceKind::Published && !r.source.trim().is_empty())
            .filter(|r| reference_in(r, dataset, protocol))
            .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v))),
    )
}

/// Production's number under a dataset and protocol: a run of the serving system measured
/// here first, else the row production reported.
pub fn production(
    research: &Research,
    metric: &str,
    dataset: &str,
    protocol: &str,
) -> Option<Mark> {
    let measured = research
        .runs
        .iter()
        .filter(|r| r.completed() && r.role.as_deref().map(str::trim) == Some("production"))
        .filter(|r| run_in(r, dataset, protocol))
        .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v)))
        .filter(|(_, v)| v.is_finite())
        .max_by_key(|(r, _)| (r.finished.unwrap_or(r.at), r.folder.clone()));
    if let Some((run, value)) = measured {
        return Some(run_mark(run, value, "Production, measured here"));
    }
    research
        .reference
        .iter()
        .filter(|r| r.kind == ReferenceKind::Production && reference_in(r, dataset, protocol))
        .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v)))
        .filter(|(_, v)| v.is_finite())
        .max_by_key(|(r, _)| r.date.or(r.added).unwrap_or(0))
        .map(|(r, v)| reference_mark(r, v))
}

/// The groups the scoreboard has a row for: each target's, each run's primary metric, then
/// each metric a final run of the project's own shares with a published or production row.
fn keys(research: &Research, plan: &Plan) -> Vec<(String, String, String)> {
    let mut keys: Vec<(String, String, String)> = Vec::new();
    let mut add = |key: (String, String, String)| {
        if !keys.contains(&key) {
            keys.push(key);
        }
    };
    for t in &plan.targets {
        if let (Some(d), Some(p)) = (trimmed(&t.dataset), trimmed(&t.protocol)) {
            add((t.metric.clone(), d.into(), p.into()));
        }
    }
    let mut rest = BTreeSet::new();
    for run in &research.runs {
        let (Some(d), Some(p)) = (trimmed(&run.dataset), trimmed(&run.evaluation_protocol)) else {
            continue;
        };
        if let Some(m) = trimmed(&run.primary_metric)
            && run.metrics.contains_key(m)
        {
            rest.insert((m.to_string(), d.to_string(), p.to_string()));
        }
        if !(run.completed() && ours(run)) {
            continue;
        }
        for metric in run.metrics.keys() {
            if research
                .reference
                .iter()
                .any(|r| reference_in(r, d, p) && r.metrics.contains_key(metric))
            {
                rest.insert((metric.clone(), d.to_string(), p.to_string()));
            }
        }
    }
    for key in rest {
        add(key);
    }
    keys
}

/// The scoreboard: per metric, dataset and protocol, the best run so far against the target,
/// the best published result and production, with the gap to each and the runs' trend.
pub fn scoreboard(research: &Research, plan: &Plan, checked: Option<u64>) -> Scoreboard {
    let mut board = Scoreboard {
        checked,
        ..Scoreboard::default()
    };
    let mut keys = keys(research, plan);
    if keys.len() > MOST_ROWS {
        board.notes.push(format!(
            "{} more metric and dataset pairs are left off; set targets for the ones that matter.",
            keys.len() - MOST_ROWS
        ));
        keys.truncate(MOST_ROWS);
    }
    for (metric, dataset, protocol) in keys {
        board
            .rows
            .push(row(research, plan, &metric, &dataset, &protocol));
    }
    let loose_refs = research
        .reference
        .iter()
        .filter(|r| trimmed(&r.dataset).is_none() || trimmed(&r.evaluation_protocol).is_none())
        .count();
    if loose_refs > 0 {
        board.notes.push(if loose_refs == 1 {
            "1 row in the reference file names no dataset or evaluation protocol, so it isn't compared.".into()
        } else {
            format!("{loose_refs} rows in the reference file name no dataset or evaluation protocol, so they aren't compared.")
        });
    }
    let loose_runs = research
        .runs
        .iter()
        .filter(|r| r.completed() && ours(r) && !r.metrics.is_empty())
        .filter(|r| trimmed(&r.dataset).is_none() || trimmed(&r.evaluation_protocol).is_none())
        .count();
    if loose_runs > 0 {
        board.notes.push(if loose_runs == 1 {
            "1 finished run names no dataset or evaluation protocol in its results file, so it isn't compared.".into()
        } else {
            format!("{loose_runs} finished runs name no dataset or evaluation protocol in their results files, so they aren't compared.")
        });
    }
    let loose_targets = plan
        .targets
        .iter()
        .filter(|t| trimmed(&t.dataset).is_none() || trimmed(&t.protocol).is_none())
        .count();
    if loose_targets > 0 {
        board.notes.push(if loose_targets == 1 {
            "1 target names no dataset or evaluation protocol, so nothing is compared with it.".into()
        } else {
            format!("{loose_targets} targets name no dataset or evaluation protocol, so nothing is compared with them.")
        });
    }
    board
}

fn row(research: &Research, plan: &Plan, metric: &str, dataset: &str, protocol: &str) -> ScoreRow {
    let mine: Vec<(&Run, f64)> = research
        .runs
        .iter()
        .filter(|r| ours(r) && run_in(r, dataset, protocol))
        .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v)))
        .filter(|(_, v)| v.is_finite())
        .collect();
    let mut done: Vec<&(&Run, f64)> = mine.iter().filter(|(r, _)| r.completed()).collect();
    done.sort_by_key(|(r, _)| (r.finished.unwrap_or(r.at), r.folder.clone()));
    let best = best_of(metric, done.iter().map(|(r, v)| (*r, *v)))
        .map(|(r, v)| run_mark(r, v, "Your run"));
    let live = best_of(
        metric,
        mine.iter()
            .filter(|(r, _)| r.status == Some(RunStatus::Running))
            .map(|(r, v)| (*r, *v)),
    )
    .map(|(r, v)| run_mark(r, v, "Running"));
    let trend: Vec<f64> = done
        .iter()
        .map(|(_, v)| *v)
        .collect::<Vec<_>>()
        .split_off(done.len().saturating_sub(TREND));
    let target = plan
        .targets
        .iter()
        .find(|t| {
            t.metric == metric
                && trimmed(&t.dataset) == Some(dataset)
                && trimmed(&t.protocol) == Some(protocol)
        })
        .cloned();
    let published =
        published_best(research, metric, dataset, protocol).map(|(r, v)| reference_mark(r, v));
    let production = production(research, metric, dataset, protocol);
    let mut verdicts = Vec::new();
    if let Some(best) = &best {
        let bars = [
            (
                Bar::Target,
                target.as_ref().map(|t| (t.value, "the target".to_string())),
            ),
            (
                Bar::Published,
                published
                    .as_ref()
                    .map(|p| (p.value, format!("{}'s published", p.name))),
            ),
            (
                Bar::Production,
                production
                    .as_ref()
                    .map(|p| (p.value, "production's".to_string())),
            ),
        ];
        for (bar, against) in bars {
            let Some((value, whose)) = against else {
                continue;
            };
            let lead = ahead(metric, best.value, value);
            let beats = better(metric, best.value, value);
            let said = if beats {
                format!(
                    "Beats {} on {metric} by {}: {} against {whose} {} on {dataset}.",
                    bar.words(),
                    number(lead.abs()),
                    number(best.value),
                    number(value)
                )
            } else if lead == 0.0 {
                format!(
                    "Level with {} on {metric}: {} on {dataset}.",
                    bar.words(),
                    number(value)
                )
            } else {
                format!(
                    "Not past {} on {metric} yet: {} against {whose} {} on {dataset}, {} to go.",
                    bar.words(),
                    number(best.value),
                    number(value),
                    number(lead.abs())
                )
            };
            verdicts.push(Verdict {
                bar,
                beats,
                ahead: lead,
                said,
            });
        }
    }
    let bar_moved = bar_moved(
        research,
        metric,
        dataset,
        protocol,
        target.as_ref(),
        best.as_ref(),
    );
    ScoreRow {
        metric: metric.into(),
        dataset: dataset.into(),
        protocol: protocol.into(),
        lower_is_better: lower_is_better(metric),
        best,
        live,
        target,
        published,
        production,
        trend,
        verdicts,
        bar_moved,
    }
}

/// Whether a newer published result has raised the bar: above the row the target was set
/// against, or added since the target was set, or since the project's best run finished.
fn bar_moved(
    research: &Research,
    metric: &str,
    dataset: &str,
    protocol: &str,
    target: Option<&Target>,
    best: Option<&Mark>,
) -> Option<String> {
    let (top, top_value) = published_best(research, metric, dataset, protocol)?;
    let when = |r: &Reference| r.added.or(r.date);
    // Against a named row: the target was set from its number.
    if let Some(name) = target.and_then(|t| t.against.as_deref()) {
        let planned = research
            .reference
            .iter()
            .filter(|r| r.name == name && reference_in(r, dataset, protocol))
            .find_map(|r| r.metrics.get(metric).map(|v| (r, *v)))?;
        if planned.0.name != top.name && better(metric, top_value, planned.1) {
            return Some(format!(
                "The bar moved: {} ({}) reports {} on {dataset}, past {}'s {} that the target was set against.",
                top.name,
                top.source,
                number(top_value),
                planned.0.name,
                number(planned.1)
            ));
        }
        return None;
    }
    // Otherwise by date: a row that came in after the plan or the best run, and is above
    // every row that was there before it.
    let since = target.and_then(|t| t.set).or(best.and_then(|b| b.at))?;
    let newer = when(top).is_some_and(|at| at > since);
    let before = best_of(
        metric,
        research
            .reference
            .iter()
            .filter(|r| r.kind == ReferenceKind::Published && !r.source.trim().is_empty())
            .filter(|r| reference_in(r, dataset, protocol))
            .filter(|r| when(r).is_none_or(|at| at <= since))
            .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v))),
    );
    if !newer || before.is_some_and(|(_, v)| !better(metric, top_value, v)) {
        return None;
    }
    let what = if target.is_some_and(|t| t.set.is_some()) {
        "since the target was set"
    } else {
        "since your best run"
    };
    let was = before.map_or_else(String::new, |(r, v)| {
        format!(", past {}'s {}", r.name, number(v))
    });
    Some(format!(
        "The bar moved {what}: {} ({}) reports {} on {dataset}{was}.",
        top.name,
        top.source,
        number(top_value)
    ))
}

// ---------------------------------------------------------------------------------------
// The paper check

/// One thing a paper needs, and whether the files show it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CheckItem {
    pub name: String,
    /// None where the files can't say either way.
    pub met: Option<bool>,
    /// What the files show, in a sentence.
    pub said: String,
    /// What's missing, in a few words, for the verdict's list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub need: Option<String>,
    pub evidence: Vec<String>,
}

/// The checklist and its verdict.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PaperCheck {
    pub ready: bool,
    pub verdict: String,
    pub items: Vec<CheckItem>,
}

/// The rows the paper is decided on: the primary targets', else the candidates' primary
/// metrics', else every row.
fn primary_rows<'a>(board: &'a Scoreboard, research: &Research) -> Vec<&'a ScoreRow> {
    let by_target: Vec<_> = board
        .rows
        .iter()
        .filter(|r| r.target.as_ref().is_some_and(|t| t.primary))
        .collect();
    if !by_target.is_empty() {
        return by_target;
    }
    let primary: BTreeSet<&str> = research
        .runs
        .iter()
        .filter_map(|r| trimmed(&r.primary_metric))
        .collect();
    let by_metric: Vec<_> = board
        .rows
        .iter()
        .filter(|r| primary.contains(r.metric.as_str()))
        .collect();
    if !by_metric.is_empty() {
        return by_metric;
    }
    board.rows.iter().collect()
}

/// The bar a method has to clear on a row: the better of the best published result,
/// production, and the baselines run here.
fn bar_of(research: &Research, row: &ScoreRow) -> Option<(String, f64)> {
    let mut bars: Vec<(String, f64)> = Vec::new();
    if let Some(p) = &row.published {
        bars.push((
            format!("{}'s published {}", p.name, number(p.value)),
            p.value,
        ));
    }
    if let Some(p) = &row.production {
        bars.push((format!("production's {}", number(p.value)), p.value));
    }
    for run in &research.runs {
        let role = run.role.as_deref().map(str::trim);
        if run.completed()
            && matches!(role, Some("baseline" | "reproduced_baseline"))
            && run_in(run, &row.dataset, &row.protocol)
            && let Some(v) = run.metrics.get(&row.metric).filter(|v| v.is_finite())
        {
            bars.push((format!("{}'s {}", run.name, number(*v)), *v));
        }
    }
    bars.into_iter()
        .reduce(|a, b| if better(&row.metric, b.1, a.1) { b } else { a })
}

/// The project's completed runs of one method on a row: its seeds.
fn seeds<'a>(research: &'a Research, method: &str, row: &ScoreRow) -> Vec<&'a Run> {
    let mut seen = BTreeSet::new();
    research
        .runs
        .iter()
        .filter(|r| r.completed() && ours(r) && r.name == method)
        .filter(|r| run_in(r, &row.dataset, &row.protocol))
        .filter(|r| r.metrics.get(&row.metric).is_some_and(|v| v.is_finite()))
        .filter(|r| {
            seen.insert(
                r.seed
                    .clone()
                    .unwrap_or_else(|| format!("run:{}", r.folder)),
            )
        })
        .collect()
}

/// Two-sided 95% critical values of Student's t, by degrees of freedom.
fn t95(df: usize) -> f64 {
    const TABLE: [f64; 30] = [
        12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160,
        2.145, 2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064, 2.060, 2.056,
        2.052, 2.048, 2.045, 2.042,
    ];
    match df {
        0 => f64::INFINITY,
        1..=30 => TABLE[df - 1],
        31..=60 => 2.000,
        61..=120 => 1.980,
        _ => 1.960,
    }
}

/// A 95% interval for the mean of differences: (mean, lower, upper).
pub fn interval(differences: &[f64]) -> Option<(f64, f64, f64)> {
    let n = differences.len();
    if n < 2 {
        return None;
    }
    let mean = differences.iter().sum::<f64>() / n as f64;
    let var = differences.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
    let half = t95(n - 1) * (var / n as f64).sqrt();
    half.is_finite().then_some((mean, mean - half, mean + half))
}

/// The differences the interval is over: paired by seed with a baseline run here where
/// every seed has one, else each seed against the bar's fixed number.
fn differences(research: &Research, row: &ScoreRow, runs: &[&Run], bar: f64) -> (Vec<f64>, String) {
    let baselines: BTreeMap<&str, f64> = research
        .runs
        .iter()
        .filter(|r| {
            r.completed()
                && matches!(
                    r.role.as_deref().map(str::trim),
                    Some("baseline" | "reproduced_baseline")
                )
                && run_in(r, &row.dataset, &row.protocol)
        })
        .filter_map(|r| Some((r.seed.as_deref()?, *r.metrics.get(&row.metric)?)))
        .collect();
    let paired: Vec<f64> = runs
        .iter()
        .filter_map(|r| {
            let base = baselines.get(r.seed.as_deref()?)?;
            Some(ahead(&row.metric, r.metrics[&row.metric], *base))
        })
        .collect();
    if paired.len() == runs.len() && paired.len() >= 2 {
        return (paired, "paired by seed with the baseline run here".into());
    }
    (
        runs.iter()
            .map(|r| ahead(&row.metric, r.metrics[&row.metric], bar))
            .collect(),
        "against the bar's single number".into(),
    )
}

/// What the results support for a paper, and what's still missing: a checklist over the
/// files, never a judgement of the science.
pub fn paper_check(research: &Research, plan: &Plan, board: &Scoreboard) -> Option<PaperCheck> {
    let rows = primary_rows(board, research);
    if rows.is_empty() {
        return None;
    }
    let mut items = Vec::new();
    // 1. Past the best published result on a matching protocol.
    let with_published: Vec<_> = rows.iter().filter(|r| r.published.is_some()).collect();
    let beaten: Vec<_> = with_published
        .iter()
        .filter(|r| r.verdict(Bar::Published).is_some_and(|v| v.beats))
        .collect();
    items.push(if with_published.is_empty() {
        CheckItem {
            name: "Beats the best published result".into(),
            met: None,
            said: "No published row shares a dataset and protocol with your runs.".into(),
            need: Some("a published row on your dataset and protocol".into()),
            evidence: vec![super::REFERENCE.into()],
        }
    } else if let Some(row) = beaten.first() {
        let mut evidence = vec![super::REFERENCE.to_string()];
        evidence.extend(row.best.as_ref().map(|b| b.file.clone()));
        CheckItem {
            name: "Beats the best published result".into(),
            met: Some(true),
            said: row
                .verdict(Bar::Published)
                .map(|v| v.said.clone())
                .unwrap_or_default(),
            need: None,
            evidence,
        }
    } else {
        let row = with_published[0];
        CheckItem {
            name: "Beats the best published result".into(),
            met: Some(false),
            said: row.verdict(Bar::Published).map_or_else(
                || format!("No finished run on {} yet.", row.dataset),
                |v| v.said.clone(),
            ),
            need: Some(format!(
                "a result past {} on {}",
                row.published.as_ref().map_or("", |p| p.name.as_str()),
                row.dataset
            )),
            evidence: vec![super::REFERENCE.into()],
        }
    });
    // The method under study on each row: the one with the best run there.
    let contenders: Vec<(&ScoreRow, String)> = rows
        .iter()
        .filter_map(|r| Some((*r, r.best.as_ref()?.name.clone())))
        .collect();
    // 2. Seeds.
    let mut short = Vec::new();
    let mut seed_files = Vec::new();
    for (row, method) in &contenders {
        let runs = seeds(research, method, row);
        seed_files.extend(runs.iter().map(|r| r.file.clone()));
        if runs.len() < plan.seeds {
            short.push(format!(
                "{} more {} on {}",
                plan.seeds - runs.len(),
                if plan.seeds - runs.len() == 1 {
                    "seed"
                } else {
                    "seeds"
                },
                row.dataset
            ));
        }
    }
    seed_files.sort();
    seed_files.dedup();
    items.push(CheckItem {
        name: format!("Repeated over {} seeds", plan.seeds),
        met: (!contenders.is_empty()).then_some(short.is_empty()),
        said: if contenders.is_empty() {
            "No finished run to repeat yet.".into()
        } else if short.is_empty() {
            format!("Every deciding result has {} seeds or more.", plan.seeds)
        } else {
            format!("Short of {} seeds: {}.", plan.seeds, short.join(", "))
        },
        need: (!short.is_empty()).then(|| short.join(", ")),
        evidence: seed_files.clone(),
    });
    // 3. An interval for the difference that excludes zero.
    let mut found = None;
    let mut tried = false;
    for (row, method) in &contenders {
        let Some((bar_words, bar)) = bar_of(research, row) else {
            continue;
        };
        let runs = seeds(research, method, row);
        tried = true;
        let (diffs, how) = differences(research, row, &runs, bar);
        if let Some((mean, lo, hi)) = interval(&diffs) {
            let clear = lo > 0.0;
            let said = format!(
                "{method} is {} {} {bar_words} on {} on average over {} seeds, 95% interval {} to {} ({how}).",
                number(mean.abs()),
                if mean >= 0.0 { "ahead of" } else { "behind" },
                row.dataset,
                diffs.len(),
                signed(lo),
                signed(hi)
            );
            if clear || found.is_none() {
                found = Some((
                    clear,
                    said,
                    runs.iter().map(|r| r.file.clone()).collect::<Vec<_>>(),
                ));
            }
            if clear {
                break;
            }
        }
    }
    items.push(match found {
        Some((clear, said, evidence)) => CheckItem {
            name: "An interval for the difference that excludes zero".into(),
            met: Some(clear),
            said,
            need: (!clear).then(|| "an interval clear of zero".into()),
            evidence,
        },
        None => CheckItem {
            name: "An interval for the difference that excludes zero".into(),
            met: if tried { Some(false) } else { None },
            said: if tried {
                "One seed gives no interval: it takes two or more.".into()
            } else {
                "Nothing to compare against yet: no published, production or baseline number on the same dataset and protocol.".into()
            },
            need: Some("an interval for the difference".into()),
            evidence: Vec::new(),
        },
    });
    // 4. More than one dataset.
    let mut held: BTreeSet<&str> = BTreeSet::new();
    let methods: BTreeSet<&str> = contenders.iter().map(|(_, m)| m.as_str()).collect();
    let mut dataset_files = Vec::new();
    for row in &board.rows {
        if !rows.iter().any(|r| r.metric == row.metric) {
            continue;
        }
        let Some(best) = &row.best else { continue };
        if !methods.contains(best.name.as_str()) {
            continue;
        }
        if let Some((_, bar)) = bar_of(research, row)
            && better(&row.metric, best.value, bar)
        {
            held.insert(row.dataset.as_str());
            dataset_files.push(best.file.clone());
        }
    }
    let missing = plan.datasets.saturating_sub(held.len());
    items.push(CheckItem {
        name: format!("Holds on {} datasets", plan.datasets),
        met: Some(missing == 0),
        said: match held.len() {
            0 => "It isn't ahead on any dataset yet.".into(),
            1 => format!("Ahead on {} only.", held.iter().next().unwrap()),
            _ => format!(
                "Ahead on {}.",
                held.iter().copied().collect::<Vec<_>>().join(", ")
            ),
        },
        need: (missing > 0).then(|| {
            if missing == 1 {
                "one more dataset".into()
            } else {
                format!("{missing} more datasets")
            }
        }),
        evidence: dataset_files,
    });
    // 5. Ablations.
    let ablations: Vec<&Run> = research
        .runs
        .iter()
        .filter(|r| {
            r.completed()
                && (r.ablation.is_some() || r.role.as_deref().map(str::trim) == Some("ablation"))
        })
        .collect();
    items.push(CheckItem {
        name: "Ablations".into(),
        met: Some(!ablations.is_empty()),
        said: match ablations.len() {
            0 => "No finished run is marked as an ablation (\"role\": \"ablation\").".into(),
            1 => "1 finished ablation.".into(),
            n => format!("{n} finished ablations."),
        },
        need: ablations.is_empty().then(|| "an ablation".into()),
        evidence: ablations.iter().map(|r| r.file.clone()).collect(),
    });
    // 6. Reproducible from the repository: the best run's config and the commit or command
    // it ran from.
    let best_runs: Vec<&Run> = contenders
        .iter()
        .filter_map(|(row, _)| {
            let folder = row.best.as_ref()?.run.as_deref()?;
            research.runs.iter().find(|r| r.folder == folder)
        })
        .collect();
    let unrecorded: Vec<&&Run> = best_runs
        .iter()
        .filter(|r| r.config.is_none() || (r.commit.is_none() && r.command.is_none()))
        .collect();
    let mut evidence: Vec<String> = best_runs.iter().map(|r| r.file.clone()).collect();
    evidence.extend(best_runs.iter().filter_map(|r| r.config.clone()));
    items.push(CheckItem {
        name: "Reproducible from the repository".into(),
        met: (!best_runs.is_empty()).then_some(unrecorded.is_empty()),
        said: if best_runs.is_empty() {
            "No finished run to reproduce yet.".into()
        } else if unrecorded.is_empty() {
            "Each deciding run keeps its config and the commit or command it ran from.".into()
        } else {
            let names: Vec<_> = unrecorded.iter().map(|r| r.name.as_str()).collect();
            format!(
                "{} {} no config file, or no commit or command, beside its results.",
                names.join(", "),
                if names.len() == 1 { "has" } else { "have" }
            )
        },
        need: (!unrecorded.is_empty()).then(|| "the config and commit of the best run".into()),
        evidence,
    });
    let needs: Vec<String> = items.iter().filter_map(|i| i.need.clone()).collect();
    let ready = needs.is_empty() && items.iter().all(|i| i.met == Some(true));
    let verdict = if ready {
        "The files support a paper on every point checked. Whether the science holds is for its reviewers.".into()
    } else {
        let mut list = needs.clone();
        let last = list.pop().unwrap_or_default();
        let list = if list.is_empty() {
            last
        } else {
            format!("{} and {last}", list.join(", "))
        };
        format!("Not yet: {list}.")
    };
    Some(PaperCheck {
        ready,
        verdict,
        items,
    })
}

// ---------------------------------------------------------------------------------------
// The literature scout's suggestions

/// What the scout proposes trying, with the paper it's from. Its numbers are never its own:
/// the reported number is the paper's row in the reference file, which the scout wrote there
/// with its source.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Suggestion {
    pub id: String,
    pub technique: String,
    /// The paper, as cited.
    pub paper: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    pub dataset: Option<String>,
    pub protocol: Option<String>,
    pub metric: Option<String>,
    /// The reference row holding what the paper reports.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    pub why: String,
    pub cost: String,
    pub risk: String,
    /// What the paper reports on the same benchmark, read from its reference row.
    pub reported: Option<f64>,
    /// The rows that number is past: published rows, production, and your best.
    pub beats: Vec<String>,
    /// How far past your best the reported number is, if it reproduces.
    pub gain: Option<f64>,
    /// Why there's no reported number, where there isn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unmatched: Option<String>,
}

impl Suggestion {
    /// The to-do a press makes of it.
    pub fn todo(&self) -> String {
        let mut words = format!("Try {} from {}", self.technique, self.paper);
        if let Some(d) = &self.dataset {
            words.push_str(&format!(" on {d}"));
        }
        if !self.beats.is_empty() {
            words.push_str(&format!(" to beat {}", join_names(&self.beats)));
        }
        words
    }

    /// The to-do's description: what to run and how to link the run back.
    pub fn todo_description(&self) -> String {
        let mut text = String::new();
        if !self.why.is_empty() {
            text.push_str(&format!("{}\n\n", self.why));
        }
        if let Some(link) = &self.link {
            text.push_str(&format!("Paper: {} ({link})\n", self.paper));
        } else {
            text.push_str(&format!("Paper: {}\n", self.paper));
        }
        if let (Some(r), Some(m)) = (self.reported, &self.metric) {
            text.push_str(&format!(
                "Reported: {m} {} on {}",
                number(r),
                self.dataset.as_deref().unwrap_or("")
            ));
            if let Some(p) = &self.protocol {
                text.push_str(&format!(" under {p}"));
            }
            text.push_str(" (the paper's number, not reproduced)\n");
        }
        if !self.cost.is_empty() {
            text.push_str(&format!("Cost: {}\n", self.cost));
        }
        if !self.risk.is_empty() {
            text.push_str(&format!("Risk: {}\n", self.risk));
        }
        text.push_str(&format!(
            "\nWrite the run's runs/<name>/results.json with \"idea\": \"{}\", so Compass's experiment ledger links it to this suggestion.",
            self.id
        ));
        text
    }
}

pub fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The scout's file: when it last looked, who, and what it found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Scout {
    pub checked: Option<u64>,
    pub by: String,
    pub suggestions: Vec<Suggestion>,
}

/// Reads `runs/suggestions.json`: `{checked, by, suggestions: [...]}` or a bare list.
pub fn read_scout(root: &Path) -> Option<Scout> {
    use serde_json::Value;
    let value = read_json(&root.join(SUGGESTIONS))?;
    let mut scout = Scout::default();
    let rows = match value {
        Value::Array(rows) => rows,
        Value::Object(mut fields) => {
            scout.checked = ["checked", "at", "date"]
                .iter()
                .find_map(|k| fields.get(*k).and_then(time_of));
            scout.by = fields
                .get("by")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into();
            match fields.remove("suggestions") {
                Some(Value::Array(rows)) => rows,
                _ => Vec::new(),
            }
        }
        _ => return None,
    };
    for (n, row) in rows.into_iter().enumerate() {
        let Value::Object(fields) = row else { continue };
        let text = |keys: &[&str]| {
            keys.iter().find_map(|k| {
                fields
                    .get(*k)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            })
        };
        let Some(technique) = text(&["technique", "method", "title"]) else {
            continue;
        };
        scout.suggestions.push(Suggestion {
            id: text(&["id"]).unwrap_or_else(|| format!("s{}", n + 1)),
            technique,
            paper: text(&["paper", "source", "citation"]).unwrap_or_default(),
            link: text(&["link", "url", "arxiv", "doi"]),
            dataset: text(&["dataset"]),
            protocol: text(&["evaluation_protocol", "protocol"]),
            metric: text(&["metric"]),
            row: text(&["row", "reference"]),
            why: text(&["why", "rationale"]).unwrap_or_default(),
            cost: text(&["cost"]).unwrap_or_default(),
            risk: text(&["risk"]).unwrap_or_default(),
            reported: None,
            beats: Vec::new(),
            gain: None,
            unmatched: None,
        });
    }
    Some(scout)
}

/// Fills each suggestion's numbers from the reference file and the scoreboard: what its
/// paper reports on the same benchmark, the rows that's past, and the gain over your best.
pub fn weigh(scout: &mut Scout, research: &Research, board: &Scoreboard) {
    for s in &mut scout.suggestions {
        let (Some(metric), Some(dataset), Some(protocol)) =
            (s.metric.clone(), s.dataset.clone(), s.protocol.clone())
        else {
            s.unmatched =
                Some("It names no metric, dataset and protocol, so nothing is compared.".into());
            continue;
        };
        let Some(name) = s.row.clone() else {
            s.unmatched = Some(
                "It names no row in the reference file, so no reported number is shown.".into(),
            );
            continue;
        };
        let Some(value) = research
            .reference
            .iter()
            .filter(|r| r.name == name && reference_in(r, &dataset, &protocol))
            .find_map(|r| r.metrics.get(&metric).copied())
            .filter(|v| v.is_finite())
        else {
            s.unmatched = Some(format!(
                "The reference file has no {name} row with {metric} on {dataset} under {protocol}."
            ));
            continue;
        };
        s.reported = Some(value);
        let mut beats: Vec<(String, f64)> = research
            .reference
            .iter()
            .filter(|r| r.name != name && reference_in(r, &dataset, &protocol))
            .filter_map(|r| {
                let v = *r.metrics.get(&metric)?;
                better(&metric, value, v).then(|| {
                    let who = match r.kind {
                        ReferenceKind::Production => "production".to_string(),
                        ReferenceKind::Published => r.name.clone(),
                    };
                    (who, v)
                })
            })
            .collect();
        let row = board
            .rows
            .iter()
            .find(|r| r.metric == metric && r.dataset == dataset && r.protocol == protocol);
        if let Some(best) = row.and_then(|r| r.best.as_ref()) {
            s.gain = Some(ahead(&metric, value, best.value));
            if better(&metric, value, best.value) {
                beats.push((format!("your best ({})", best.name), best.value));
            }
        }
        if let Some(prod) = row.and_then(|r| r.production.as_ref())
            && prod.run.is_some()
            && better(&metric, value, prod.value)
            && !beats.iter().any(|(w, _)| w == "production")
        {
            beats.push(("production".into(), prod.value));
        }
        beats.dedup_by(|a, b| a.0 == b.0);
        s.beats = beats.into_iter().map(|(w, _)| w).collect();
    }
}

// ---------------------------------------------------------------------------------------
// The experiment ledger

/// What came of an idea.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// No run has tried it.
    Untried,
    /// Its runs are still going.
    Running,
    /// It did better than what came before it.
    Held,
    /// It didn't.
    DidNotHold,
    /// Nothing comparable to tell, or the record says so.
    Inconclusive,
}

impl Outcome {
    pub fn words(self) -> &'static str {
        match self {
            Outcome::Untried => "Not tried",
            Outcome::Running => "Running",
            Outcome::Held => "Held",
            Outcome::DidNotHold => "Didn't hold",
            Outcome::Inconclusive => "Inconclusive",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "confirmed" | "held" | "supported" | "positive" => Some(Self::Held),
            "refuted" | "rejected" | "negative" | "did not hold" | "didn't hold" => {
                Some(Self::DidNotHold)
            }
            "inconclusive" | "unclear" | "mixed" => Some(Self::Inconclusive),
            _ => None,
        }
    }
}

/// An idea and the runs that tested it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Idea {
    pub id: String,
    pub title: String,
    pub why: String,
    /// The scout's suggestion it came from, or the run that named it.
    pub from: String,
    pub runs: Vec<String>,
    pub outcome: Outcome,
    /// The outcome is a run's own record of it, not measured by Compass.
    pub recorded: bool,
    pub said: String,
}

/// Each idea tried or suggested, with its runs and what came of them: the scout's
/// suggestions, then the ideas runs name that no suggestion has.
pub fn ledger(research: &Research, scout: Option<&Scout>) -> Vec<Idea> {
    let mut ideas: Vec<Idea> = Vec::new();
    let mut named: BTreeMap<String, Vec<&Run>> = BTreeMap::new();
    for run in &research.runs {
        if let Some(idea) = trimmed(&run.idea) {
            named.entry(idea.to_string()).or_default().push(run);
        }
    }
    if let Some(scout) = scout {
        for s in &scout.suggestions {
            let runs = named.remove(&s.id).unwrap_or_default();
            let metric = s
                .metric
                .clone()
                .or_else(|| runs.iter().find_map(|r| r.primary_metric.clone()));
            let (outcome, recorded, said) = judge(research, &runs, metric.as_deref());
            ideas.push(Idea {
                id: s.id.clone(),
                title: format!("{} from {}", s.technique, s.paper),
                why: s.why.clone(),
                from: SUGGESTIONS.into(),
                runs: runs.iter().map(|r| r.folder.clone()).collect(),
                outcome,
                recorded,
                said,
            });
        }
    }
    for (id, runs) in named {
        let metric = runs
            .iter()
            .find_map(|r| trimmed(&r.primary_metric).map(String::from));
        let (outcome, recorded, said) = judge(research, &runs, metric.as_deref());
        let why = runs
            .iter()
            .find_map(|r| trimmed(&r.hypothesis).map(String::from))
            .unwrap_or_default();
        ideas.push(Idea {
            title: id.clone(),
            id,
            why,
            from: runs.first().map(|r| r.file.clone()).unwrap_or_default(),
            runs: runs.iter().map(|r| r.folder.clone()).collect(),
            outcome,
            recorded,
            said,
        });
    }
    ideas
}

/// What came of an idea's runs: a run's own record first, else its best finished run against
/// the best finished run that didn't test it, on the same metric, dataset and protocol.
fn judge(research: &Research, runs: &[&Run], metric: Option<&str>) -> (Outcome, bool, String) {
    if let Some(run) = runs.iter().find(|r| r.outcome.is_some()) {
        let outcome = run
            .outcome
            .as_deref()
            .and_then(Outcome::parse)
            .unwrap_or(Outcome::Inconclusive);
        let why = trimmed(&run.outcome_why).map_or_else(String::new, |w| format!(": {w}"));
        return (
            outcome,
            true,
            format!("{} as {} records it{why}.", outcome.words(), run.name),
        );
    }
    if runs.is_empty() {
        return (
            Outcome::Untried,
            false,
            "No run names this idea yet.".into(),
        );
    }
    let done: Vec<&&Run> = runs.iter().filter(|r| r.completed()).collect();
    if done.is_empty() {
        let outcome = if runs.iter().any(|r| r.going()) {
            Outcome::Running
        } else {
            Outcome::Inconclusive
        };
        let said = if outcome == Outcome::Running {
            "Its runs haven't finished.".to_string()
        } else {
            "None of its runs finished.".to_string()
        };
        return (outcome, false, said);
    }
    let Some(metric) = metric else {
        return (
            Outcome::Inconclusive,
            false,
            "Its runs name no primary metric to judge it by.".into(),
        );
    };
    let folders: BTreeSet<&str> = runs.iter().map(|r| r.folder.as_str()).collect();
    for run in &done {
        let (Some(dataset), Some(protocol)) =
            (trimmed(&run.dataset), trimmed(&run.evaluation_protocol))
        else {
            continue;
        };
        let Some(value) = run.metrics.get(metric).copied() else {
            continue;
        };
        let before = best_of(
            metric,
            research
                .runs
                .iter()
                .filter(|r| r.completed() && !folders.contains(r.folder.as_str()))
                .filter(|r| run_in(r, dataset, protocol))
                .filter_map(|r| r.metrics.get(metric).map(|v| (r, *v))),
        );
        let Some((base, base_value)) = before else {
            continue;
        };
        let held = better(metric, value, base_value);
        let said = format!(
            "{} reached {metric} {} on {dataset}, {} {}'s {}.",
            run.name,
            number(value),
            if held { "past" } else { "not past" },
            base.name,
            number(base_value)
        );
        return (
            if held {
                Outcome::Held
            } else {
                Outcome::DidNotHold
            },
            false,
            said,
        );
    }
    (
        Outcome::Inconclusive,
        false,
        format!("No other finished run shares its dataset and protocol on {metric}."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A study on two datasets: published rows, production's number, a target set against
    /// TIGER, two seeds of the method, a reproduced baseline, an ablation, an idea that
    /// didn't hold and one still running, and the scout's suggestion.
    pub(crate) fn study() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        write_study(dir.path());
        dir
    }

    pub(crate) fn write_study(root: &Path) {
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "runs/reference.json",
            r#"[{"name": "SASRec", "source": "Kang and McAuley 2018", "year": 2018, "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {"NDCG@10": 0.0318}},
                {"name": "TIGER", "source": "Rajput et al. 2023", "year": 2023, "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {"NDCG@10": 0.0384}},
                {"name": "HSTU", "source": "Zhai et al. 2024", "year": 2024, "added": "2026-12-10", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {"NDCG@10": 0.0410}},
                {"name": "Serving ranker", "kind": "production", "source": "Serving dashboard", "date": "2026-12-01", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {"NDCG@10": 0.0350}},
                {"name": "TIGER", "source": "Rajput et al. 2023", "dataset": "Sports", "evaluation_protocol": "leave-one-out", "metrics": {"NDCG@10": 0.0181}}]"#,
        );
        write(
            "runs/targets.json",
            r#"{"seeds": 3, "targets": [{"metric": "NDCG@10", "dataset": "Beauty", "protocol": "leave-one-out", "value": 0.0400, "against": "TIGER", "primary": true, "set": "2026-11-01", "why": "Past TIGER by a clear margin"}]}"#,
        );
        let run = |folder: &str, body: &str| write(&format!("runs/{folder}/results.json"), body);
        run(
            "ours-s1",
            r#"{"method": "Ours", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "seed": 1, "finished": "2026-11-20", "primary_metric": "NDCG@10", "metrics": {"NDCG@10": 0.0395}}"#,
        );
        run(
            "ours-s2",
            r#"{"method": "Ours", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "seed": 2, "finished": "2026-11-25", "commit": "abc123", "metrics": {"NDCG@10": 0.0401}}"#,
        );
        write("runs/ours-s2/config.json", "{}");
        run(
            "ours-sports",
            r#"{"method": "Ours", "dataset": "Sports", "evaluation_protocol": "leave-one-out", "status": "done", "seed": 1, "finished": "2026-11-26", "metrics": {"NDCG@10": 0.0190}}"#,
        );
        run(
            "tiger",
            r#"{"method": "TIGER, reproduced", "role": "reproduced_baseline", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "seed": 1, "finished": "2026-11-10", "metrics": {"NDCG@10": 0.0372}}"#,
        );
        run(
            "no-codebook",
            r#"{"method": "Ours without the codebook", "role": "ablation", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "finished": "2026-11-27", "metrics": {"NDCG@10": 0.0330}}"#,
        );
        run(
            "text",
            r#"{"method": "Text IDs", "idea": "text-ids", "hypothesis": "Titles carry what IDs miss", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "primary_metric": "NDCG@10", "status": "done", "finished": "2026-11-28", "metrics": {"NDCG@10": 0.0360}}"#,
        );
        run(
            "hstu-try",
            r#"{"method": "HSTU", "idea": "hstu", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "running", "progress": 0.5, "metrics": {"NDCG@10": 0.0420}}"#,
        );
        write(
            "runs/suggestions.json",
            r#"{"checked": "2026-12-10", "by": "claude", "suggestions": [{"id": "hstu", "technique": "HSTU", "paper": "Zhai et al. 2024", "link": "https://arxiv.org/abs/2402.17152", "metric": "NDCG@10", "dataset": "Beauty", "protocol": "leave-one-out", "row": "HSTU", "why": "Long-sequence attention", "cost": "2 GPU days", "risk": "Needs long histories"},
                {"id": "loose", "technique": "Something", "paper": "Nobody 2025"}]}"#,
        );
    }

    fn read(dir: &tempfile::TempDir) -> Research {
        super::super::research(dir.path())
    }

    #[test]
    fn the_scoreboard_sets_the_best_run_against_target_published_and_production() {
        let dir = study();
        let research = read(&dir);
        let board = &research.scoreboard;
        assert_eq!(board.rows[0].dataset, "Beauty", "the target's row first");
        let beauty = &board.rows[0];
        let best = beauty.best.as_ref().unwrap();
        assert_eq!((best.name.as_str(), best.value), ("Ours", 0.0401));
        assert_eq!(
            beauty.live.as_ref().unwrap().value,
            0.0420,
            "a running run is live, not best"
        );
        assert_eq!(beauty.target.as_ref().unwrap().value, 0.0400);
        assert_eq!(beauty.published.as_ref().unwrap().name, "HSTU");
        let production = beauty.production.as_ref().unwrap();
        assert_eq!(
            (production.value, production.source.as_str()),
            (0.0350, "Serving dashboard")
        );
        assert_eq!(
            beauty.trend,
            vec![0.0395, 0.0401, 0.0360],
            "own runs only, in finish order"
        );
        assert!(beauty.verdict(Bar::Target).unwrap().beats);
        assert!(!beauty.verdict(Bar::Published).unwrap().beats);
        let prod = beauty.verdict(Bar::Production).unwrap();
        assert!(prod.beats, "{prod:?}");
        assert_eq!(
            prod.said,
            "Beats production on NDCG@10 by 0.0051: 0.0401 against production's 0.0350 on Beauty."
        );
        let sports = board.rows.iter().find(|r| r.dataset == "Sports").unwrap();
        assert!(sports.production.is_none() && sports.target.is_none());
        assert!(board.notes.is_empty(), "{:?}", board.notes);
    }

    #[test]
    fn a_production_run_measured_here_stands_before_the_reported_row() {
        let dir = study();
        fs::create_dir_all(dir.path().join("runs/prod")).unwrap();
        fs::write(
            dir.path().join("runs/prod/results.json"),
            r#"{"method": "Serving ranker", "role": "production", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "metrics": {"NDCG@10": 0.0405}}"#,
        )
        .unwrap();
        let research = read(&dir);
        let beauty = &research.scoreboard.rows[0];
        let production = beauty.production.as_ref().unwrap();
        assert_eq!(
            (production.value, production.source.as_str()),
            (0.0405, "Production, measured here")
        );
        assert_eq!(
            beauty.best.as_ref().unwrap().value,
            0.0401,
            "production isn't one of yours"
        );
        let verdict = beauty.verdict(Bar::Production).unwrap();
        assert!(!verdict.beats);
        assert!(
            verdict
                .said
                .starts_with("Not past production on NDCG@10 yet"),
            "{}",
            verdict.said
        );
    }

    /// The Brief, the page a project opens on, says the same in its Scoreboard finding.
    #[test]
    fn the_brief_says_where_the_research_stands() {
        let dir = study();
        let tracked = super::super::Tracked::new(dir.path(), super::super::Kind::Research);
        let project = super::super::read(&tracked, 1_800_000_000_000);
        let brief = super::super::brief::read(&project);
        let finding = brief
            .findings
            .iter()
            .find(|f| f.title == "Scoreboard")
            .unwrap_or_else(|| panic!("{:#?}", brief.findings));
        for words in [
            "Beats production on NDCG@10 by 0.0051",
            "The bar moved: HSTU",
            "A paper still needs a result past HSTU on Beauty",
        ] {
            assert!(
                finding.detail.contains(words),
                "{words:?}: {}",
                finding.detail
            );
        }
        assert!(finding.evidence.contains(&"runs/targets.json".to_string()));
    }

    #[test]
    fn rows_without_a_dataset_or_protocol_are_left_out_and_said_so() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("runs/a")).unwrap();
        fs::write(
            dir.path().join("runs/reference.json"),
            r#"[{"name": "TIGER", "source": "Rajput et al. 2023", "metrics": {"NDCG@10": 0.0384}}]"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("runs/a/results.json"),
            r#"{"method": "Ours", "status": "done", "metrics": {"NDCG@10": 0.05}}"#,
        )
        .unwrap();
        let research = read(&dir);
        assert!(research.scoreboard.rows.is_empty());
        assert_eq!(
            research.scoreboard.notes.len(),
            2,
            "{:?}",
            research.scoreboard.notes
        );
    }

    #[test]
    fn the_paper_check_says_what_is_still_missing() {
        let dir = study();
        let research = read(&dir);
        let check = research.paper_check.as_ref().unwrap();
        assert!(!check.ready);
        assert_eq!(
            check.verdict,
            "Not yet: a result past HSTU on Beauty, 1 more seed on Beauty, an interval clear of zero and one more dataset."
        );
        let met: Vec<_> = check.items.iter().map(|i| i.met).collect();
        assert_eq!(
            met,
            vec![
                Some(false),
                Some(false),
                Some(false),
                Some(false),
                Some(true),
                Some(true)
            ],
            "{:#?}",
            check.items
        );
        assert!(
            check.items[3].said.contains("Sports"),
            "{}",
            check.items[3].said
        );
        assert!(
            check.items[5]
                .evidence
                .contains(&"runs/ours-s2/config.json".to_string())
        );
    }

    #[test]
    fn an_interval_is_a_t_interval_over_the_differences() {
        let (mean, lo, hi) = interval(&[0.002, 0.004, 0.003]).unwrap();
        assert!((mean - 0.003).abs() < 1e-12);
        // The standard deviation is 0.001, and t at two degrees of freedom 4.303.
        assert!((hi - mean - 4.303 * 0.001 / 3f64.sqrt()).abs() < 1e-9);
        assert!(lo > 0.0, "clear of zero: {lo}");
        let (_, lo, hi) = interval(&[0.004, -0.001, 0.003]).unwrap();
        assert!(lo < 0.0 && hi > 0.0, "across zero: {lo} {hi}");
        assert!(interval(&[0.1]).is_none());
    }

    #[test]
    fn a_suggestion_takes_its_numbers_from_the_reference_file() {
        let dir = study();
        let research = read(&dir);
        let scout = research.scout.as_ref().unwrap();
        assert!(scout.checked.is_some());
        let hstu = &scout.suggestions[0];
        assert_eq!(hstu.reported, Some(0.0410));
        assert_eq!(
            hstu.beats,
            vec!["SASRec", "TIGER", "production", "your best (Ours)"]
        );
        assert!((hstu.gain.unwrap() - 0.0009).abs() < 1e-9);
        assert_eq!(
            hstu.todo(),
            "Try HSTU from Zhai et al. 2024 on Beauty to beat SASRec, TIGER, production and your best (Ours)"
        );
        assert!(hstu.todo_description().contains("\"idea\": \"hstu\""));
        let loose = &scout.suggestions[1];
        assert!(loose.reported.is_none() && loose.unmatched.is_some());
    }

    #[test]
    fn the_bar_moved_when_a_newer_paper_passes_the_row_planned_against() {
        let dir = study();
        let research = read(&dir);
        assert_eq!(
            research.scoreboard.rows[0].bar_moved.as_deref(),
            Some(
                "The bar moved: HSTU (Zhai et al. 2024) reports 0.0410 on Beauty, past TIGER's 0.0384 that the target was set against."
            )
        );
        // Without a row named, by date: HSTU came in after the best run finished.
        let text = fs::read_to_string(dir.path().join("runs/targets.json")).unwrap();
        fs::write(
            dir.path().join("runs/targets.json"),
            text.replace(r#""against": "TIGER", "#, "")
                .replace(r#""set": "2026-11-01", "#, ""),
        )
        .unwrap();
        let research = read(&dir);
        let moved = research.scoreboard.rows[0].bar_moved.clone().unwrap();
        assert!(
            moved.starts_with("The bar moved since your best run: HSTU"),
            "{moved}"
        );
        // A newer paper that isn't above what came before isn't a moved bar.
        let refs = fs::read_to_string(dir.path().join("runs/reference.json")).unwrap();
        fs::write(
            dir.path().join("runs/reference.json"),
            refs.replace("0.0410", "0.0380"),
        )
        .unwrap();
        assert!(read(&dir).scoreboard.rows[0].bar_moved.is_none());
    }

    #[test]
    fn the_ledger_ties_each_idea_to_its_runs_and_what_came_of_them() {
        let dir = study();
        let research = read(&dir);
        let ledger = &research.ledger;
        let hstu = ledger.iter().find(|i| i.id == "hstu").unwrap();
        assert_eq!(
            (hstu.outcome, hstu.runs.clone()),
            (Outcome::Running, vec!["hstu-try".to_string()])
        );
        assert_eq!(hstu.title, "HSTU from Zhai et al. 2024");
        let loose = ledger.iter().find(|i| i.id == "loose").unwrap();
        assert_eq!(loose.outcome, Outcome::Untried);
        let text = ledger.iter().find(|i| i.id == "text-ids").unwrap();
        assert_eq!(text.outcome, Outcome::DidNotHold);
        assert!(!text.recorded);
        assert_eq!(text.why, "Titles carry what IDs miss");
        assert_eq!(
            text.said,
            "Text IDs reached NDCG@10 0.0360 on Beauty, not past Ours's 0.0401."
        );
        // A run's own record stands, and says it's the record.
        let path = dir.path().join("runs/text/results.json");
        let body = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            body.replace(
                r#""status""#,
                r#""outcome": "inconclusive", "outcome_why": "One seed only", "status""#,
            ),
        )
        .unwrap();
        let research = read(&dir);
        let text = research.ledger.iter().find(|i| i.id == "text-ids").unwrap();
        assert_eq!((text.outcome, text.recorded), (Outcome::Inconclusive, true));
        assert_eq!(
            text.said,
            "Inconclusive as Text IDs records it: One seed only."
        );
    }
}
