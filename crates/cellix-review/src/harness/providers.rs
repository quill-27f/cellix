//! Model declarations supplied by the user. Runner IDs are names, never commands.
use super::{Contract, Proposal, check_text, modules, read_bytes};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Registry {
    schema_version: u16,
    providers: Vec<Provider>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    id: String,
    runner: String,
    models: Vec<Model>,
}

/// The source and reference apply to the model's declared capabilities and efforts.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Model {
    id: String,
    capabilities: Vec<String>,
    reasoning_efforts: Vec<String>,
    source: Source,
    reference: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Source {
    ProviderDeclared,
    LocallyVerified,
    UserConfigured,
    EmpiricalEvidence,
    UnverifiedAssumption,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Pin {
    provider: String,
    runner: String,
    model: Model,
    reasoning_effort: Option<String>,
}

pub fn check_id(id: &str) -> Result<(), String> {
    if id.len() > 128
        || !id.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".:_-".contains(&c))
    {
        return Err(format!("invalid registry identifier {id:?}"));
    }
    Ok(())
}

pub(super) fn unique_ids<'a>(ids: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for id in ids {
        check_id(id)?;
        if !seen.insert(id) {
            return Err(format!("duplicate registry identifier {id:?}"));
        }
    }
    Ok(())
}

impl Model {
    fn validate(&self) -> Result<(), String> {
        check_id(&self.id)?;
        check_text(&self.reference, "capability source reference")?;
        unique_ids(self.capabilities.iter().map(String::as_str))?;
        unique_ids(self.reasoning_efforts.iter().map(String::as_str))
    }
}

impl Pin {
    pub(super) fn validate(&self, contract: &Contract) -> Result<(), String> {
        check_id(&self.provider)?;
        check_id(&self.runner)?;
        self.model.validate()?;
        if let Some(effort) = &self.reasoning_effort
            && !self.model.reasoning_efforts.contains(effort)
        {
            return Err(format!(
                "reasoning effort {effort:?} is unavailable for {}",
                self.model.id
            ));
        }
        for module in modules()
            .iter()
            .chain(contract.extensions.iter())
            .filter(|m| contract.modules.iter().any(|r| r.id == m.id))
        {
            for capability in &module.required_capabilities {
                if !self.model.capabilities.contains(capability) {
                    return Err(format!(
                        "{} requires {capability}; model {} does not declare it",
                        module.id, self.model.id
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Registry {
    pub fn read(path: &Path) -> Result<Self, String> {
        let bytes = read_bytes(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let registry: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if registry.schema_version != 1 {
            return Err(format!(
                "unsupported provider registry schema {}",
                registry.schema_version
            ));
        }
        unique_ids(registry.providers.iter().map(|p| p.id.as_str()))?;
        for p in &registry.providers {
            check_id(&p.runner)?;
            unique_ids(p.models.iter().map(|m| m.id.as_str()))?;
            for model in &p.models {
                model.validate()?;
            }
        }
        Ok(registry)
    }

    pub fn recommend(
        &self,
        proposal: &mut Proposal,
        provider: &str,
        model: &str,
        effort: Option<&str>,
    ) -> Result<(), String> {
        if proposal.strategy.preferred_lead.is_some() {
            return Err("select either a preferred lead or a registry model".into());
        }
        let p = self
            .providers
            .iter()
            .find(|p| p.id == provider)
            .ok_or_else(|| format!("unknown provider {provider:?}"))?;
        let m = p
            .models
            .iter()
            .find(|m| m.id == model)
            .ok_or_else(|| format!("unknown model {model:?} for {provider}"))?;
        let pin = Pin {
            provider: p.id.clone(),
            runner: p.runner.clone(),
            model: m.clone(),
            reasoning_effort: effort.map(str::to_owned),
        };
        pin.validate(&proposal.contract)?;
        proposal.strategy.recommended_model = Some(pin);
        Ok(())
    }
}
