use serde::{Deserialize, Serialize};

/// Only named objectives and the outcome of the latest structured test are needed
/// in the Brief. Shell commands, stdout and agent transcripts stay out of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engineering {
    pub scope: Option<(String, String)>,
    pub check: Option<(u64, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    pub summary: String,
    pub findings: Vec<Finding>,
    pub comparisons: Vec<Comparison>,
    pub comparison_finding: Option<usize>,
    pub recommendations: Vec<Recommendation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_record_digest: Option<String>,
    pub latest_evidence_at: Option<u64>,
    /// The evidence an agent's summary may cite, by id: each a short statement read from
    /// the project, carrying every number a summary may repeat. Only what changes the
    /// story is here (not to-do counts, a running run's metrics or a test's time), so the
    /// revision they make moves on meaningful evidence alone.
    pub facts: Vec<Fact>,
}

/// One citable statement of evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub role: String,
    pub name: String,
    pub dataset: String,
    pub protocol: String,
    pub metric: String,
    pub value: String,
    pub evidence: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// A stable name for it, from its title: what a summary cites it by.
    pub id: String,
    pub title: String,
    pub detail: String,
    pub provenance: String,
    pub source_id: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    pub id: String,
    pub title: String,
    pub reason: String,
    pub evidence: Vec<String>,
    pub benefit: String,
    pub priority: String,
    pub effort: Option<String>,
    pub dependencies: Vec<String>,
    pub acceptance: Vec<String>,
    pub status: String,
}

impl Recommendation {
    pub fn work_description(&self) -> String {
        let mut description = format!(
            "{}\n\nExpected benefit\n{}\n\nAcceptance criteria\n{}\n\nEvidence\n{}",
            self.reason,
            self.benefit,
            self.acceptance.join("\n"),
            self.evidence.join("\n")
        );
        if !self.dependencies.is_empty() {
            description.push_str(&format!(
                "\n\nDependencies\n{}",
                self.dependencies.join("\n")
            ));
        }
        description
    }
}
