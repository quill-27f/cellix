//! Portable harness proposals. A proposal describes the requested work and carries no
//! authority to run it. The catalog order is stable, including shared prerequisites.
pub mod assessment;
pub mod providers;

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const MAX_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub id: String,
    pub version: u16,
    requires: Vec<String>,
    required_capabilities: Vec<String>,
    gates: Vec<String>,
}

pub fn modules() -> Vec<Module> {
    serde_json::from_str(include_str!("modules.json")).expect("built-in methodology catalog")
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    schema_version: u16,
    pub contract: Contract,
    pub strategy: Strategy,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Contract {
    pub objective: String,
    pub acceptance_criteria: Vec<String>,
    pub modules: Vec<ModuleRef>,
    pub required_gates: Vec<String>,
    authorization: Authorization,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleRef {
    pub id: String,
    pub version: u16,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Authorization {
    HumanApprovalSubscriptionOnly,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Strategy {
    pub preferred_lead: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recommended_model: Option<providers::Pin>,
    topology: Topology,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Topology {
    SingleLead,
}

fn check_text(value: &str, name: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(format!("{name} needs 1 to 4096 bytes of plain text"));
    }
    Ok(())
}

pub fn preview(
    objective: &str,
    requested: &[&str],
    criteria: &[&str],
    lead: Option<&str>,
) -> Result<Proposal, String> {
    check_text(objective, "objective")?;
    if let Some(name) = lead {
        check_text(name, "preferred lead")?;
    }
    if criteria.len() > 32 {
        return Err("at most 32 project-specific acceptance criteria are supported".into());
    }
    for criterion in criteria {
        check_text(criterion, "acceptance criterion")?;
    }
    let catalog = modules();
    let mut selected = BTreeSet::new();
    let mut pending = requested.to_vec();
    if pending.is_empty() {
        pending.push("engineering");
    }
    while let Some(id) = pending.pop() {
        let module = catalog
            .iter()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("unknown module {id:?}; see cellix harness modules"))?;
        if selected.insert(id) {
            pending.extend(module.requires.iter().map(String::as_str));
        }
    }
    let mut modules = Vec::new();
    let mut required_gates = Vec::new();
    for module in &catalog {
        if selected.contains(module.id.as_str()) {
            modules.push(ModuleRef {
                id: module.id.clone(),
                version: module.version,
            });
            required_gates.extend_from_slice(&module.gates);
        }
    }
    let proposal = Proposal {
        schema_version: 1,
        contract: Contract {
            objective: objective.to_owned(),
            acceptance_criteria: criteria.iter().map(|s| s.to_string()).collect(),
            modules,
            required_gates,
            authorization: Authorization::HumanApprovalSubscriptionOnly,
        },
        strategy: Strategy {
            preferred_lead: lead.map(str::to_owned),
            topology: Topology::SingleLead,
            recommended_model: None,
        },
    };
    if serde_json::to_vec_pretty(&proposal)
        .map_err(|e| e.to_string())?
        .len()
        + 1
        > MAX_BYTES
    {
        return Err("proposal exceeds 64 KiB".into());
    }
    Ok(proposal)
}

/// Check the schema, each pinned module and its required gates before exposing a proposal.
pub fn parse(bytes: &[u8]) -> Result<Proposal, String> {
    if bytes.len() > MAX_BYTES {
        return Err("proposal exceeds 64 KiB".into());
    }
    let proposal: Proposal = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if proposal.schema_version != 1 {
        return Err(format!(
            "unsupported harness schema {}",
            proposal.schema_version
        ));
    }
    let contract = &proposal.contract;
    let ids: Vec<_> = contract.modules.iter().map(|m| m.id.as_str()).collect();
    let criteria: Vec<_> = contract
        .acceptance_criteria
        .iter()
        .map(String::as_str)
        .collect();
    let expected = preview(
        &contract.objective,
        &ids,
        &criteria,
        proposal.strategy.preferred_lead.as_deref(),
    )?;
    let pins = |modules: &[ModuleRef]| -> BTreeSet<(String, u16)> {
        modules.iter().map(|m| (m.id.clone(), m.version)).collect()
    };
    if contract.modules.len() != expected.contract.modules.len()
        || pins(&contract.modules) != pins(&expected.contract.modules)
    {
        return Err("module versions or prerequisites do not match the catalog".into());
    }
    if !expected
        .contract
        .required_gates
        .iter()
        .all(|gate| contract.required_gates.contains(gate))
    {
        return Err("a required methodology gate is missing".into());
    }
    if let Some(pin) = &proposal.strategy.recommended_model {
        if proposal.strategy.preferred_lead.is_some() {
            return Err("select either a preferred lead or a registry model".into());
        }
        pin.validate(&contract.modules)?;
    }
    for gate in &contract.required_gates {
        check_text(gate, "required gate")?;
    }
    Ok(proposal)
}

pub const FILE_NAME: &str = "cellix-harness.json";

/// Read one complete regular file without following a link in its final component.
/// Callers handling untrusted requests must select the parent directory themselves.
pub fn read_file(path: &Path) -> io::Result<Proposal> {
    parse(&read_bytes(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub(crate) fn open_regular(path: &Path) -> io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("file is a reparse point"));
        }
    }
    if !metadata.is_file() {
        return Err(io::Error::other("expected a regular file"));
    }
    Ok(file)
}

/// Only a proposal with a unique workspace file may be shared with a client.
pub fn read_shared_file(path: &Path) -> io::Result<Proposal> {
    let file = open_regular(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if file.metadata()?.nlink() != 1 {
            return Err(io::Error::other("Shared proposal must have a single link."));
        }
    }
    #[cfg(windows)]
    {
        use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The handle is borrowed from the live File and the output has the API's exact layout.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // A successful call initialized the output structure.
        if unsafe { info.assume_init() }.nNumberOfLinks != 1 {
            return Err(io::Error::other("Shared proposal must have a single link."));
        }
    }
    parse(&read_bounded(file)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    read_bounded(open_regular(path)?)
}

fn read_bounded(file: std::fs::File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "file exceeds 64 KiB",
        ));
    }
    Ok(bytes)
}

/// Return whether this call created the portable file. Existing proposals are
/// compared as typed values so hand-formatted JSON survives repeated adoption.
pub fn save(root: &Path, proposal: &Proposal) -> io::Result<bool> {
    let target = root.join(FILE_NAME);
    let existing = || -> io::Result<bool> {
        if &read_file(&target)? == proposal {
            return Ok(false);
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "workspace already has a different harness proposal",
        ))
    };
    match existing() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        result => return result,
    }
    let mut bytes = serde_json::to_vec_pretty(proposal)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        bytes = serde_json::to_vec(proposal)?;
    }
    parse(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let mut staged = tempfile::Builder::new()
        .prefix(".cellix-harness-")
        .tempfile_in(root)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&target) {
        Ok(_) => {
            #[cfg(unix)]
            std::fs::File::open(root)?.sync_all()?;
            Ok(true)
        }
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => existing(),
        Err(error) => Err(error.error),
    }
}
