//! Descriptive contrasts for an existing study. No ranking across datasets, no
//! guessing which of several lookalike records the author intended.
use super::*;
use cellix_wire::compass::scoreboard::ReferenceKind;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Method {
    Local(String),
    Paper(String, String),
    Production(String, String),
}

impl Method {
    fn label(&self) -> String {
        match self {
            Self::Local(name) => name.clone(),
            Self::Paper(name, _) => format!("{name} (published)"),
            Self::Production(name, _) => format!("{name} (production)"),
        }
    }

    fn citation(&self) -> Option<&str> {
        match self {
            Self::Local(_) => None,
            Self::Paper(_, source) | Self::Production(_, source) => Some(source),
        }
    }
}

/// Keep choices by identity across refreshes. The server and other windows
/// never see a change when someone browses the evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    candidate: Method,
    baseline: Method,
    metric: String,
}

struct Record<'a> {
    dataset: &'a str,
    protocol: &'a str,
    metrics: &'a BTreeMap<String, f64>,
    run: Option<&'a Run>,
}

type Methods<'a> = BTreeMap<Method, Vec<Record<'a>>>;

fn methods(research: &Research) -> Methods<'_> {
    let mut groups = Methods::new();
    for run in &research.runs {
        if run.completed() && !run.status_inferred {
            groups
                .entry(Method::Local(run.name.clone()))
                .or_default()
                .push(Record {
                    dataset: run.dataset.as_deref().unwrap_or("").trim(),
                    protocol: run.evaluation_protocol.as_deref().unwrap_or("").trim(),
                    metrics: &run.metrics,
                    run: Some(run),
                });
        }
    }
    for row in &research.reference {
        let kind = match row.kind {
            ReferenceKind::Published => Method::Paper,
            ReferenceKind::Production => Method::Production,
        };
        groups
            .entry(kind(row.name.clone(), row.source.clone()))
            .or_default()
            .push(Record {
                dataset: row.dataset.as_deref().unwrap_or("").trim(),
                protocol: row.evaluation_protocol.as_deref().unwrap_or("").trim(),
                metrics: &row.metrics,
                run: None,
            });
    }
    groups
}

fn initial(research: &Research, methods: &Methods<'_>) -> Option<Comparison> {
    let candidate = research
        .runs
        .iter()
        .filter(|run| run.completed() && !run.status_inferred && !run.metrics.is_empty())
        .min_by_key(|run| {
            let priority = match run.role.as_deref() {
                Some("candidate") => 0,
                Some("reproduced_baseline" | "previous_best" | "baseline") => 2,
                _ => 1,
            };
            (
                priority,
                std::cmp::Reverse(run.finished.unwrap_or(run.at)),
                &run.folder,
            )
        })?;
    let name = Method::Local(candidate.name.clone());
    let metric = candidate
        .primary_metric
        .as_ref()
        .or_else(|| {
            research
                .plan
                .targets
                .iter()
                .find(|t| t.primary)
                .map(|t| &t.metric)
        })
        .or_else(|| candidate.metrics.keys().next())?;
    let baseline = methods
        .iter()
        .filter(|(key, _)| **key != name)
        .min_by_key(|(key, records)| {
            let role = records
                .iter()
                .filter_map(|row| row.run?.role.as_deref())
                .map(|role| match role {
                    "reproduced_baseline" => 0,
                    "baseline" | "previous_best" => 1,
                    _ => 4,
                })
                .min();
            (
                role.unwrap_or(if key.citation().is_some() { 2 } else { 4 }),
                !records.iter().any(|r| r.metrics.contains_key(metric)),
            )
        })?
        .0
        .clone();
    Some(Comparison {
        candidate: name,
        baseline,
        metric: metric.clone(),
    })
}

struct Estimate<'a> {
    value: f64,
    seeds: BTreeSet<&'a str>,
}

fn estimate<'a>(records: &[&Record<'a>], metric: &str) -> Result<Estimate<'a>, &'static str> {
    if records.is_empty() {
        return Err("No matching record");
    }
    let mut seeds = BTreeSet::new();
    let mut value = 0.0;
    for row in records {
        let Some(score) = row.metrics.get(metric).filter(|v| v.is_finite()) else {
            return Err("Metric missing");
        };
        value += score / records.len() as f64;
        if let Some(seed) = row
            .run
            .and_then(|r| r.seed.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            seeds.insert(seed);
        }
    }
    if records.len() > 1 {
        if seeds.len() != records.len() {
            return Err("Ambiguous records");
        }
        let revisions: BTreeSet<_> = records
            .iter()
            .filter_map(|r| r.run)
            .map(|r| (&r.commit, &r.idea, &r.ablation, &r.role))
            .collect();
        if revisions.len() != 1 {
            return Err("Mixed runs");
        }
    }
    if !value.is_finite() {
        return Err("Out of range");
    }
    Ok(Estimate { value, seeds })
}

/// A label and its arithmetic come from the same check, including the
/// overall count. Never fall back to a different split or a subset of seeds.
struct Contrast<'a> {
    dataset: &'a str,
    protocol: &'a str,
    scores: [Option<f64>; 2],
    delta: Result<f64, &'static str>,
    mean: Option<String>,
}

impl<'a> Contrast<'a> {
    fn new(
        (dataset, protocol): (&'a str, &'a str),
        [left, right]: [Vec<&Record<'_>>; 2],
        pick: &Comparison,
    ) -> Self {
        let l = estimate(&left, &pick.metric);
        let b = estimate(&right, &pick.metric);
        let delta = match (&l, &b) {
            (Err(why), _) | (_, Err(why)) => Err(*why),
            _ if dataset.is_empty() => Err("Dataset missing"),
            _ if protocol.is_empty() => Err("Protocol missing"),
            (Ok(l), Ok(b)) if pick.baseline.citation().is_none() && l.seeds != b.seeds => {
                Err("Different seeds")
            }
            (Ok(l), Ok(b)) if (l.value - b.value).is_finite() => Ok(l.value - b.value),
            _ => Err("Out of range"),
        };
        let scores = [l.ok().map(|e| e.value), b.ok().map(|e| e.value)];
        let mean = if left.len() > 1 && scores[0].is_some() {
            let scope = if right.len() > 1 && scores[1].is_some() {
                "Both"
            } else {
                "Model"
            };
            Some(format!("{scope} · Mean of {} seeds", left.len()))
        } else if right.len() > 1 && scores[1].is_some() {
            Some(format!("Baseline · Mean of {} seeds", right.len()))
        } else {
            None
        };
        Self {
            dataset,
            protocol,
            scores,
            delta,
            mean,
        }
    }
}

fn verdict(rows: &[Contrast<'_>]) -> String {
    let (mut higher, mut lower, mut same) = (0, 0, 0);
    for delta in rows.iter().filter_map(|row| row.delta.ok()) {
        if delta > 0.0 {
            higher += 1;
        } else if delta < 0.0 {
            lower += 1;
        } else {
            same += 1;
        }
    }
    let compared = higher + lower + same;
    if compared == 0 {
        return "No aligned scores. Check the missing evidence below.".into();
    }
    if compared == rows.len() && (higher == compared || lower == compared || same == compared) {
        let direction = if higher > 0 {
            "higher"
        } else if lower > 0 {
            "lower"
        } else {
            "unchanged"
        };
        return if compared == 1 {
            format!("The model score is {direction} on {}.", rows[0].dataset)
        } else {
            format!("The model score is {direction} in all {compared} comparisons.")
        };
    }
    format!(
        "{higher} higher, {lower} lower, {same} tied. Matched {compared} of {} dataset and protocol pairs.",
        rows.len()
    )
}

fn shown(value: f64) -> String {
    if value != 0.0 && !(0.0001..10000.).contains(&value.abs()) {
        format!("{value:.2e}")
    } else {
        format!("{value:.4}")
    }
}

fn next<'a, T: PartialEq>(
    mut values: impl Iterator<Item = &'a T> + Clone,
    selected: &T,
) -> Option<&'a T> {
    let first = values.clone().next();
    if !values.any(|v| v == selected) {
        return first;
    }
    values.next().or(first)
}

const DETAILS: &str = "study:sources";
const ALL: &str = "study:all";

pub(in crate::compass::view) fn draw(
    pen: &mut Pen,
    page: &Page,
    study: &Research,
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    if !study
        .runs
        .iter()
        .any(|r| r.completed() && !r.status_inferred)
    {
        return r;
    }
    let groups = methods(study);
    let Some(default) = initial(study, &groups) else {
        return r;
    };
    if !groups.values().flatten().any(|row| !row.dataset.is_empty()) {
        return r;
    }
    let pick = page.brief.comparison.as_deref().unwrap_or(&default);
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    let heading = pen.theme.heading;
    let reset = Hit::BriefCompare(None);
    let (Some(a), Some(b)) = (groups.get(&pick.candidate), groups.get(&pick.baseline)) else {
        r += pen.para(
            (x, r),
            "The selected comparison changed on disk.",
            (text, NOTE),
            right,
        );
        return controls(
            pen,
            page,
            (x, r, right),
            vec![("Reset comparison", reset, false)],
        );
    };
    let mut pairs = BTreeMap::new();
    for (side, records) in [a, b].into_iter().enumerate() {
        for row in records {
            pairs
                .entry((row.dataset, row.protocol))
                .or_insert_with(|| [Vec::new(), Vec::new()])[side]
                .push(row);
        }
    }
    let metric = &pick.metric;
    let rows: Vec<_> = pairs
        .into_iter()
        .map(|(key, records)| Contrast::new(key, records, pick))
        .collect();
    let title = format!(
        "{} vs {} · {metric}",
        pick.candidate.label(),
        pick.baseline.label()
    );
    r += pen.para((x, r), &title, (heading, 110), right);
    if let Some(source) = pick.baseline.citation() {
        let words = if source.is_empty() {
            "Source missing"
        } else {
            source
        };
        r += pen.para((x, r), words, (quiet, NOTE), right);
    }
    r += pen.para((x, r), &verdict(&rows), (text, 100), right);
    if study.runs.len() >= cellix_wire::compass::MOST_RUNS {
        r += pen.para(
            (x, r),
            "Run limit reached. Later folders may be missing from this comparison.",
            (quiet, NOTE),
            right,
        );
    }
    let mut actions = vec![];
    let change = |new| Hit::BriefCompare(Some(Box::new(new)));
    if let Some(candidate) = next(
        groups.keys().filter(|key| matches!(key, Method::Local(_))),
        &pick.candidate,
    ) && candidate != &pick.candidate
    {
        let baseline = if candidate == &pick.baseline {
            &pick.candidate
        } else {
            &pick.baseline
        };
        actions.push((
            "Next model",
            change(Comparison {
                candidate: candidate.clone(),
                baseline: baseline.clone(),
                metric: metric.clone(),
            }),
            false,
        ));
    }
    if let Some(base) = next(
        groups.keys().filter(|key| **key != pick.candidate),
        &pick.baseline,
    ) && base != &pick.baseline
    {
        actions.push((
            "Next baseline",
            change(Comparison {
                baseline: base.clone(),
                ..pick.clone()
            }),
            false,
        ));
    }
    let metrics: BTreeSet<_> = a
        .iter()
        .chain(b)
        .flat_map(|row| row.metrics.keys().cloned())
        .collect();
    if let Some(metric) = next(metrics.iter(), metric)
        && metric != &pick.metric
    {
        actions.push((
            "Next metric",
            change(Comparison {
                metric: metric.clone(),
                ..pick.clone()
            }),
            false,
        ));
    }
    let expanded = page.brief.expanded.as_deref();
    let details = expanded == Some(DETAILS);
    let all = expanded == Some(ALL);
    actions.push((
        if details {
            "Hide sources"
        } else {
            "Check sources"
        },
        Hit::BriefExpand(DETAILS.into()),
        false,
    ));
    if rows.len() > 4 {
        actions.push((
            if all { "Show fewer" } else { "More datasets" },
            Hit::BriefExpand(ALL.into()),
            false,
        ));
    }
    if page.brief.comparison.is_some() {
        actions.push(("Reset", reset, false));
    }
    r = controls(pen, page, (x, r, right), actions);
    let wide = right.saturating_sub(x) >= 60;
    let cols = [
        right.saturating_sub(30),
        right.saturating_sub(19),
        right.saturating_sub(8),
    ];
    if wide {
        pen.words(
            (x, r),
            "Dataset and protocol",
            (quiet, false, NOTE),
            cols[0] - 11,
        );
        for (col, label) in cols.into_iter().zip(["Model", "Baseline", "Change"]) {
            pen.words_right((col, r), label, (quiet, NOTE));
        }
        r += 1;
    }
    let limit = if all { 40 } else { 4 };
    for row in rows.iter().take(limit) {
        let dataset = row.dataset;
        let protocol = row.protocol;
        let [model, base] = row
            .scores
            .map(|v| v.map(shown).unwrap_or_else(|| "—".into()));
        let delta = match row.delta {
            Ok(v) if v > 0.0 => format!("+{}", shown(v)),
            Ok(v) => shown(v),
            Err(_) => "—".into(),
        };
        let name = format!(
            "{} · {}",
            if dataset.is_empty() {
                "Unknown dataset"
            } else {
                dataset
            },
            if protocol.is_empty() {
                "Unspecified"
            } else {
                protocol
            }
        );
        let name = match &row.mean {
            Some(label) => format!("{name} · {label}"),
            None => name,
        };
        let values = [model, base, delta];
        if wide {
            let height = pen.para((x, r), &name, (text, NOTE), cols[0] - 11);
            for (col, value) in cols.into_iter().zip(&values) {
                pen.words_right((col, r), value, (text, 100));
            }
            r += height;
        } else {
            r += pen.para((x, r), &name, (text, 100), right);
            r += pen.para(
                (x, r),
                &format!(
                    "Model {} · Baseline {} · Change {}",
                    values[0], values[1], values[2]
                ),
                (text, NOTE),
                right,
            );
        }
        if let Err(why) = row.delta {
            r += pen.para((x, r), why, (quiet, NOTE), right);
        }
    }
    if rows.len() > limit {
        r += pen.para(
            (x, r),
            &format!(
                "Showing {limit} of {} groups. See Research for all records.",
                rows.len()
            ),
            (quiet, NOTE),
            right,
        );
    }
    let note = if rows
        .iter()
        .any(|r| r.dataset.is_empty() || r.protocol.is_empty())
    {
        "Match dataset and protocol before comparing scores."
    } else {
        "Model minus baseline. Scores alone cannot establish reproduction or significance."
    };
    r += pen.para((x, r), note, (quiet, NOTE), right);
    if details {
        let excluded = study
            .runs
            .iter()
            .filter(|run| !run.completed() || run.status_inferred)
            .count();
        if excluded > 0 {
            let words = count(excluded, "run excluded", "runs excluded");
            r += pen.para(
                (x, r),
                &format!("{words} without explicit completion."),
                (quiet, NOTE),
                right,
            );
        }
        let check = "Before replay, verify data splits, configuration, commit and seeds.";
        r += pen.para((x, r), check, (text, NOTE), right);
        for (side, record) in a
            .iter()
            .map(|v| ("Model", v))
            .chain(b.iter().map(|v| ("Baseline", v)))
            .take(16)
        {
            let info = match record.run {
                Some(run) => format!(
                    "{} · seed {} · {} · {}",
                    run.file,
                    run.seed.as_deref().unwrap_or("unknown"),
                    run.commit.as_deref().unwrap_or("commit unknown"),
                    run.config.as_deref().unwrap_or("config unknown")
                ),
                None => "runs/reference.json".into(),
            };
            let value = record
                .metrics
                .get(metric)
                .map(|&v| shown(v))
                .unwrap_or_else(|| "—".into());
            r += pen.para(
                (x, r),
                &format!(
                    "{side} · {} · {} · {value} · {info}",
                    record.dataset, record.protocol
                ),
                (quiet, NOTE),
                right,
            );
        }
        if a.len() + b.len() > 16 {
            r += pen.para(
                (x, r),
                "First 16 records shown. See Research for the rest.",
                (quiet, NOTE),
                right,
            );
        }
    }
    r + 1
}
