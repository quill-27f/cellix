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
    for module in ordered.iter().chain(extensions) {
        if module.version == 0 || module.gates.is_empty() || module.gates.len() > 32 {
            return Err(format!(
                "{} needs a positive version and 1–32 acceptance gates",
                module.id
            ));
        }
        unique_ids(module.requires.iter().map(String::as_str))?;
        unique_ids(module.required_capabilities.iter().map(String::as_str))?;
        if module.guidance.len() > 16 {
            return Err("a methodology supports up to 16 guidance notes".into());
        }
        for note in &module.guidance {
            check_text(note, "methodology guidance")?;
        }
        for gate in &module.gates {
            check_text(gate, "module gate")?;
        }
        for (field, gates) in [
            ("independent_gates", &module.independent_gates),
            ("executed_run_gates", &module.executed_run_gates),
            ("rendered_gates", &module.rendered_gates),
        ] {
            let mut seen = BTreeSet::new();
            for gate in gates {
                if !module.gates.contains(gate) || !seen.insert(gate) {
                    return Err(format!(
                        "{}: {field} must name distinct module gates",
                        module.id
                    ));
                }
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::{parse, preview, preview_with_modules};
    use serde_json::json;

    #[test]
    fn selected_methodologies_declare_the_evidence_each_gate_requires() {
        let science_review = "Record independent scientific and reproducibility findings.";
        let manuscript = "Record an independent review of the manuscript and its limitations.";
        let run =
            "Link the executed experiment and its data, configuration, results and limitations.";
        let gate = "Examine the field recording.";
        let ordinary = "Plan an independent review of the next experiment.";
        let base = json!({"id":"field","version":2,"requires":["science"],"required_capabilities":[],
            "gates":[gate,ordinary]});
        let mut typed = base.clone();
        typed["independent_gates"] = json!([gate]);
        typed["executed_run_gates"] = json!([gate]);
        let extension: Module = serde_json::from_value(typed.clone()).unwrap();

        let project = preview_with_modules(
            "Compare recordings",
            &["field", "publication"],
            &[],
            None,
            &[extension],
        )
        .unwrap();
        let reopened = parse(&serde_json::to_vec(&project).unwrap()).unwrap();
        assert_eq!(
            reopened.contract.independent_gates(),
            [science_review, manuscript, gate].map(String::from).into()
        );
        assert_eq!(
            reopened.contract.executed_run_gates(),
            [run, gate].map(String::from).into()
        );

        let production = preview("Ship", &["production"], &[], None)
            .unwrap()
            .contract;
        assert_eq!(
            production.independent_gates(),
            [science_review.to_owned()].into()
        );
        assert_eq!(production.executed_run_gates(), [run.to_owned()].into());
        let ui = preview("Design", &["ui"], &[], None).unwrap().contract;
        assert!(ui.independent_gates().is_empty() && ui.executed_run_gates().is_empty());

        for field in ["independent_gates", "executed_run_gates"] {
            for invalid in [json!([ordinary, ordinary]), json!(["Unknown gate."])] {
                let mut broken = serde_json::to_value(&project).unwrap();
                broken["contract"]["extensions"][0][field] = invalid;
                let error = parse(&serde_json::to_vec(&broken).unwrap()).unwrap_err();
                assert!(error.contains(field), "{error}");
            }
        }

        // Keep the exact typed serialization used by approval IDs for an older extension.
        let legacy: Module = serde_json::from_value(base).unwrap();
        assert_eq!(
            serde_json::to_string(&legacy).unwrap(),
            r#"{"id":"field","version":2,"requires":["science"],"required_capabilities":[],"gates":["Examine the field recording.","Plan an independent review of the next experiment."]}"#
        );
        let old_project =
            preview_with_modules("Compare recordings", &["field"], &[], None, &[legacy]).unwrap();
        assert_eq!(
            old_project.contract.independent_gates(),
            [science_review.to_owned()].into()
        );
        let serialized = serde_json::to_string(&old_project).unwrap();
        assert!(
            !serialized.contains("independent_gates") && !serialized.contains("executed_run_gates")
        );
    }
}
