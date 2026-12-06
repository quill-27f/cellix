//! A proposed execution strategy. The contract still owns acceptance and authorization.
use super::{
    FILE_NAME, MAX_BYTES, Proposal, Topology, parse, providers::unique_ids, read_file, read_limited,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Workflow {
    pub id: String,
    pub version: u16,
    pub max_parallel: u8,
    pub roles: Vec<Role>,
    pub stages: Vec<Stage>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub id: String,
    pub execution: Execution,
    pub required_capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preferred_providers: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Execution {
    Lead,
    NativeDelegate,
    SeparateSession,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub role: String,
    pub outcome: String,
    pub after: Vec<String>,
    pub max_attempts: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Condition>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub stage: String,
    pub outcome: StageOutcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StageOutcome {
    Reported,
    Completed,
    ChangesRequested,
    Blocked,
}

impl Workflow {
    pub(super) fn validate(&self) -> Result<(), String> {
        unique_ids(std::iter::once(self.id.as_str()))?;
        if self.version == 0
            || !(1..=8).contains(&self.max_parallel)
            || !(1..=8).contains(&self.roles.len())
            || !(1..=32).contains(&self.stages.len())
        {
            return Err(
                "choose a positive workflow version, 1–8 roles, 1–32 stages and 1–8 parallel assignments"
                    .into(),
            );
        }
        unique_ids(self.roles.iter().map(|role| role.id.as_str()))?;
        unique_ids(self.stages.iter().map(|stage| stage.id.as_str()))?;
        if self
            .roles
            .iter()
            .filter(|r| r.execution == Execution::Lead)
            .count()
            != 1
        {
            return Err("a workflow requires exactly one lead role".into());
        }
        for role in &self.roles {
            unique_ids(role.required_capabilities.iter().map(String::as_str))?;
            unique_ids(role.preferred_providers.iter().map(String::as_str))?;
            if !self.stages.iter().any(|stage| stage.role == role.id) {
                return Err(format!("role {} has no stage", role.id));
            }
        }
        for stage in &self.stages {
            super::check_text(&stage.outcome, "stage outcome")?;
            unique_ids(stage.after.iter().map(String::as_str))?;
            if !self.roles.iter().any(|r| r.id == stage.role)
                || !(1..=4).contains(&stage.max_attempts)
            {
                return Err(format!(
                    "stage {} needs a declared role and 1–4 attempts",
                    stage.id
                ));
            }
            if stage
                .when
                .as_ref()
                .is_some_and(|c| !stage.after.contains(&c.stage))
            {
                return Err(format!(
                    "condition for {} must refer to a declared dependency",
                    stage.id
                ));
            }
        }
        let mut resolved = BTreeSet::new();
        while resolved.len() < self.stages.len() {
            let before = resolved.len();
            for stage in &self.stages {
                if stage.after.iter().all(|id| resolved.contains(id)) {
                    resolved.insert(stage.id.clone());
                }
            }
            if resolved.len() == before {
                return Err("workflow stages contain an unknown or cyclic dependency".into());
            }
        }
        Ok(())
    }

    fn topology(&self) -> Topology {
        if self.roles.len() == 1 {
            Topology::SingleLead
        } else {
            Topology::LeadWithSpecialists
        }
    }
}

pub fn templates() -> Vec<Workflow> {
    serde_json::from_str(include_str!("workflows.json")).expect("built-in strategy templates")
}

/// Keep the default topology as small as the mandatory acceptance gates allow.
/// Native delegation remains an explicit choice when the environment supports it.
pub fn recommended(proposal: &Proposal) -> &'static str {
    if proposal.contract.independent_gates().is_empty() {
        "single-lead"
    } else {
        "independent-review"
    }
}

pub fn select(proposal: &mut Proposal, id: &str) -> Result<(), String> {
    let workflow = if id == "single-lead" {
        None
    } else {
        Some(
            templates()
                .into_iter()
                .find(|w| w.id == id)
                .ok_or_else(|| format!("unknown strategy {id:?}"))?,
        )
    };
    apply(proposal, workflow)
}

fn apply(proposal: &mut Proposal, workflow: Option<Workflow>) -> Result<(), String> {
    if let Some(w) = &workflow {
        w.validate()?;
    }
    proposal.strategy.topology = workflow
        .as_ref()
        .map_or(Topology::SingleLead, Workflow::topology);
    proposal.strategy.workflow = workflow;
    Ok(())
}

pub(super) fn check(proposal: &Proposal) -> Result<(), String> {
    if let Some(w) = &proposal.strategy.workflow {
        w.validate()?;
    }
    if proposal.strategy.topology
        != proposal
            .strategy
            .workflow
            .as_ref()
            .map_or(Topology::SingleLead, Workflow::topology)
    {
        return Err("strategy topology does not match the declared roles".into());
    }
    Ok(())
}

/// Keep the exact project and execution settings the Architect saw. Reopening the
/// draft only changes the proposed workflow, and requires that the base still matches.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub base: Proposal,
    #[serde(deserialize_with = "Option::deserialize")]
    pub workflow: Option<Workflow>,
}

pub fn context(root: &Path) -> Result<Draft, String> {
    let base = read_file(&root.join(FILE_NAME)).map_err(|e| e.to_string())?;
    let workflow = if base.strategy.workflow.is_some() {
        base.strategy.workflow.clone()
    } else {
        templates().into_iter().find(|w| w.id == recommended(&base))
    };
    Ok(Draft { base, workflow })
}

pub fn propose(root: &Path, file: &Path) -> Result<Proposal, String> {
    let bytes = read_limited(file, 2 * MAX_BYTES).map_err(|e| e.to_string())?;
    let draft: Draft = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let mut current = read_file(&root.join(FILE_NAME)).map_err(|e| e.to_string())?;
    if draft.base != current {
        return Err(
            "the Architect draft differs from the saved base proposal; refresh its context".into(),
        );
    }
    apply(&mut current, draft.workflow)?;
    let candidate = serde_json::to_vec_pretty(&current).map_err(|e| e.to_string())?;
    if candidate.len() + 1 > MAX_BYTES {
        return Err("proposal exceeds 64 KiB".into());
    }
    parse(&candidate)
}
