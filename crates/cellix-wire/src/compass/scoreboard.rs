use serde::{Deserialize, Serialize};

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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    pub targets: Vec<Target>,
    pub seeds: usize,
    pub datasets: usize,
}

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

/// A number on the scoreboard, with the row it's from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scoreboard {
    pub rows: Vec<ScoreRow>,
    /// Plain sentences: rows that couldn't be compared, and why.
    pub notes: Vec<String>,
    /// When the literature scout last checked the published rows.
    pub checked: Option<u64>,
}

/// One thing a paper needs, and whether the files show it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaperCheck {
    pub ready: bool,
    pub verdict: String,
    pub items: Vec<CheckItem>,
}

/// What the scout proposes trying, with the paper it's from. Its numbers are never its own:
/// the reported number is the paper's row in the reference file, which the scout wrote there
/// with its source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

/// The scout's file: when it last looked, who, and what it found.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scout {
    pub checked: Option<u64>,
    pub by: String,
    pub suggestions: Vec<Suggestion>,
}

/// What came of an idea.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    pub fn parse(word: &str) -> Option<Self> {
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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

pub fn join_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
