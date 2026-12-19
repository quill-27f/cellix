use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Draft {
    Matches,
    Changed,
    Missing,
    Unreadable,
}

impl Draft {
    pub fn detail(&self) -> &'static str {
        match self {
            Self::Matches => "The saved proposal matches the approved revision.",
            Self::Changed => "The saved proposal has changed since approval.",
            Self::Missing => "The saved proposal is missing from this workspace.",
            Self::Unreadable => "The saved proposal could not be validated.",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Coordination {
    pub sequence: u64,
    pub request: String,
    pub revision: String,
    pub recorded_at: u64,
    pub change: CoordinationChange,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoordinationChange {
    Incident {
        provider: String,
        failure: String,
        automatic_successor: Option<String>,
    },
    Transfer {
        provider: String,
    },
    Availability {
        provider: String,
        status: String,
    },
}

impl std::fmt::Display for CoordinationChange {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Incident {
                provider,
                failure,
                automatic_successor,
            } => {
                write!(
                    output,
                    "Provider {provider} reported {}",
                    failure.replace('_', " ")
                )?;
                if let Some(next) = automatic_successor {
                    write!(output, ". Leadership transferred automatically to {next}")?;
                }
                Ok(())
            }
            Self::Transfer { provider } => write!(output, "Leadership transferred to {provider}"),
            Self::Availability { provider, status } => {
                write!(output, "Provider {provider} marked {status}")
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub task: String,
    pub title: String,
    pub revision: String,
    pub accepted_at: u64,
    pub artifacts: BTreeMap<String, String>,
    pub run_sources: BTreeMap<String, BTreeMap<String, String>>,
    pub reviews: BTreeMap<String, Review>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Review {
    pub reviewer: String,
    pub finding: String,
    pub verdict: String,
    pub path: String,
    pub sha256: String,
}

impl Outcome {
    pub fn paths(&self) -> Vec<String> {
        self.artifacts
            .keys()
            .chain(self.run_sources.values().flat_map(|run| run.keys()))
            .chain(self.reviews.values().map(|r| &r.path))
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
}

/// A recurring finding in independent reviews of work pinned to this revision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RecurringFinding {
    pub gate: String,
    pub tasks: usize,
    /// Receipt keys and workspace-relative evidence paths, bounded for the Brief.
    pub examples: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Approved {
    pub revision: String,
    pub record_digest: String,
    pub draft: Draft,
    pub lead: Option<String>,
    pub provider_availability: BTreeMap<String, String>,
    pub coordination_count: usize,
    pub recent_coordination: Vec<Coordination>,
    /// Native task and approval records keyed by the recommendation ID.
    pub recommendation_states: BTreeMap<String, super::brief_actions::State>,
    pub recurring_finding: Option<RecurringFinding>,
    pub outcome_count: usize,
    pub recent_outcomes: Vec<Outcome>,
}
