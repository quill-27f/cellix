//! Methodologies are data. Carry the selected definitions with the approved
//! project contract so reopening it does not depend on a machine-local catalog.
use super::{Module, check_text, modules, providers::unique_ids, read_bytes};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema_version: u16,
    modules: Vec<Module>,
}

/// Load the declarations. Preview and catalog inspection both resolve and validate them in compose.
pub fn read(path: &Path) -> Result<Vec<Module>, String> {
    let bytes = read_bytes(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let catalog: Catalog = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if catalog.schema_version != 1 {
        return Err("unsupported methodology catalog schema".into());
    }
    Ok(catalog.modules)
}

/// Inspect all definitions, in the same dependency order used by a preview.
pub fn list(path: &Path) -> Result<Vec<Module>, String> {
    compose(&read(path)?)
}

pub(super) fn compose(extensions: &[Module]) -> Result<Vec<Module>, String> {
    let mut ordered = modules();
    if extensions.len() > 32 {
        return Err("a catalog supports at most 32 extension modules".into());
    }
    unique_ids(ordered.iter().chain(extensions).map(|m| m.id.as_str()))?;
    for module in extensions {
        if module.version == 0 || module.gates.is_empty() || module.gates.len() > 32 {
            return Err(format!(
                "{} needs a positive version and 1–32 acceptance gates",
                module.id
            ));
        }
        unique_ids(module.requires.iter().map(String::as_str))?;
        unique_ids(module.required_capabilities.iter().map(String::as_str))?;
        for gate in &module.gates {
            check_text(gate, "module gate")?;
        }
    }

    // Sort independent definitions by id; dependencies always come first.
    let mut pending = extensions.to_vec();
    pending.sort_by(|a, b| a.id.cmp(&b.id));
    let mut resolved: BTreeSet<_> = ordered.iter().map(|m| m.id.clone()).collect();
    while !pending.is_empty() {
        let index = pending
            .iter()
            .position(|m| m.requires.iter().all(|id| resolved.contains(id)))
            .ok_or_else(|| format!("unknown or cyclic prerequisites for {}", pending[0].id))?;
        let module = pending.remove(index);
        resolved.insert(module.id.clone());
        ordered.push(module);
    }
    Ok(ordered)
}
