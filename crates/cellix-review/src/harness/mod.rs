//! Portable harness proposals. A proposal describes the requested work and carries no
//! authority to run it. The catalog order is stable, including shared prerequisites.
pub mod assessment;
pub mod catalog;
pub mod providers;
pub mod workflow;

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub id: String,
    pub version: u16,
    requires: Vec<String>,
    required_capabilities: Vec<String>,
    gates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    guidance: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    independent_gates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    executed_run_gates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    rendered_gates: Vec<String>,
}

pub fn modules() -> Vec<Module> {
    serde_json::from_str(include_str!("modules.json")).expect("built-in methodology catalog")
}

/// Retrieve one versioned methodology when the task needs its guidance.
pub fn guide(id: &str, contract: Option<&Contract>) -> Result<Module, String> {
    if contract.is_some_and(|c| !c.modules.iter().any(|m| m.id == id)) {
        return Err(format!(
            "methodology {id:?} is outside this project contract"
        ));
    }
    let extensions = contract.map_or(&[][..], |c| c.extensions.as_slice());
    catalog::compose(extensions)?
        .into_iter()
        .find(|module| module.id == id)
        .ok_or_else(|| format!("unknown methodology {id:?}"))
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    extensions: Vec<Module>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worker_limit: Option<u8>,
    authorization: Authorization,
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModuleRef {
    pub id: String,
    pub version: u16,
}

impl Contract {
    pub fn worker_limit(&self) -> u8 {
        self.worker_limit.unwrap_or(1)
    }

    pub fn set_worker_limit(&mut self, limit: u8) -> Result<(), String> {
        if !(1..=8).contains(&limit) {
            return Err("choose a worker limit from 1 to 8".into());
        }
        self.worker_limit = Some(limit);
        Ok(())
    }

    /// Gates that require findings from an independent review.
    pub fn independent_gates(&self) -> BTreeSet<String> {
        self.module_values(|module| &module.independent_gates)
    }

    /// Gates that require evidence from an executed experiment.
    pub fn executed_run_gates(&self) -> BTreeSet<String> {
        self.module_values(|module| &module.executed_run_gates)
    }

    /// Gates whose evidence includes a decodable capture of the rendered application.
    pub fn rendered_gates(&self) -> BTreeSet<String> {
        self.module_values(|module| &module.rendered_gates)
    }

    pub fn required_capabilities(&self) -> BTreeSet<String> {
        self.module_values(|module| &module.required_capabilities)
    }

    fn module_values(&self, select: fn(&Module) -> &[String]) -> BTreeSet<String> {
        modules()
            .iter()
            .chain(&self.extensions)
            .filter(|module| {
                self.modules
                    .iter()
                    .any(|pin| pin.id == module.id && pin.version == module.version)
            })
            .flat_map(|module| select(module).iter().cloned())
            .collect()
    }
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
    /// Operator-approved preference order for logical leadership during an outage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback_leads: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recommended_model: Option<providers::Pin>,
    topology: Topology,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<workflow::Workflow>,
}

impl Strategy {
    pub fn has_model_pin(&self) -> bool {
        self.recommended_model.is_some()
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
enum Topology {
    SingleLead,
    LeadWithSpecialists,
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
    preview_with_modules(objective, requested, criteria, lead, &[])
}

pub fn preview_with_modules(
    objective: &str,
    requested: &[&str],
    criteria: &[&str],
    lead: Option<&str>,
    extensions: &[Module],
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
    let catalog = catalog::compose(extensions)?;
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
            for gate in &module.gates {
                if !required_gates.contains(gate) {
                    required_gates.push(gate.clone());
                }
            }
        }
    }
    let proposal = Proposal {
        schema_version: 1,
        contract: Contract {
            objective: objective.to_owned(),
            acceptance_criteria: criteria.iter().map(|s| s.to_string()).collect(),
            extensions: catalog
                .iter()
                .filter(|m| {
                    selected.contains(m.id.as_str()) && extensions.iter().any(|e| e.id == m.id)
                })
                .cloned()
                .collect(),
            modules,
            required_gates,
            worker_limit: None,
            authorization: Authorization::HumanApprovalSubscriptionOnly,
        },
        strategy: Strategy {
            preferred_lead: lead.map(str::to_owned),
            topology: Topology::SingleLead,
            workflow: None,
            recommended_model: None,
            fallback_leads: Vec::new(),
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
    workflow::check(&proposal)?;
    let contract = &proposal.contract;
    if !(1..=8).contains(&contract.worker_limit()) {
        return Err("choose a worker limit from 1 to 8".into());
    }
    let ids: Vec<_> = contract.modules.iter().map(|m| m.id.as_str()).collect();
    let criteria: Vec<_> = contract
        .acceptance_criteria
        .iter()
        .map(String::as_str)
        .collect();
    let expected = preview_with_modules(
        &contract.objective,
        &ids,
        &criteria,
        proposal.strategy.preferred_lead.as_deref(),
        &contract.extensions,
    )?;
    if expected.contract.extensions.len() != contract.extensions.len() {
        return Err("unused module definitions in contract".into());
    }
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
    let fallbacks = &proposal.strategy.fallback_leads;
    if fallbacks.len() > 8 || fallbacks.iter().collect::<BTreeSet<_>>().len() != fallbacks.len() {
        return Err("give at most eight distinct fallback providers in preference order".into());
    }
    for provider in fallbacks {
        providers::check_id(provider)?;
    }
    if let Some(pin) = &proposal.strategy.recommended_model {
        if !fallbacks.is_empty() {
            return Err("a pinned model requires an explicitly reviewed leadership change".into());
        }
        if proposal.strategy.preferred_lead.is_some() {
            return Err("select either a preferred lead or a registry model".into());
        }
        pin.validate(contract)?;
    }
    for gate in &contract.required_gates {
        check_text(gate, "required gate")?;
    }
    Ok(proposal)
}

/// Where a project's harness is kept: in its `.cellix` folder, beside the draft and the roles
/// the harness writes, which are committed from there too.
pub const FILE_NAME: &str = cellix_wire::compass::HARNESS_FILE;
/// Where it was kept before 0.29: the project's root. It's read there while nothing is at
/// `FILE_NAME`, and the next save moves it.
pub const LEGACY_FILE_NAME: &str = "cellix-harness.json";
/// The folder `FILE_NAME` is in.
const DIR: &str = ".cellix";

/// The file a workspace's harness is read from: `.cellix/harness.json`, or the root's
/// `cellix-harness.json` while only that one is there.
pub fn path(root: &Path) -> PathBuf {
    let new = root.join(FILE_NAME);
    let old = root.join(LEGACY_FILE_NAME);
    if std::fs::symlink_metadata(&new).is_err() && std::fs::symlink_metadata(&old).is_ok() {
        old
    } else {
        new
    }
}

/// The `.cellix` folder a harness is written into, made if it isn't there. A link standing
/// in for it is refused, as a link in the file's own place is: what's written stays in the
/// project.
fn harness_dir(root: &Path) -> io::Result<PathBuf> {
    let dir = root.join(DIR);
    match std::fs::symlink_metadata(&dir) {
        Ok(meta) if meta.file_type().is_dir() => {}
        Ok(_) => return Err(io::Error::other(format!("{DIR} isn't a folder"))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => std::fs::create_dir(&dir)?,
        Err(error) => return Err(error),
    }
    Ok(dir)
}

/// Whether the `.cellix` folder, where there is one, is a real folder and not a link: what a
/// client is shared is read only from inside the project.
pub fn dir_is_own(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join(DIR)).map_or(true, |meta| meta.file_type().is_dir())
}

/// Takes away the harness at the project's root once it's been written to `.cellix`.
fn retire_legacy(root: &Path, read_from: &Path) -> io::Result<()> {
    if read_from == root.join(LEGACY_FILE_NAME) {
        std::fs::remove_file(read_from)?;
    }
    Ok(())
}

/// Read one complete regular file without following a link in its final component.
/// Callers handling untrusted requests must select the parent directory themselves.
pub fn read_file(path: &Path) -> io::Result<Proposal> {
    parse(&read_bytes(path)?).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Opens a file to read, only if it's a regular one: never waiting, as opening a pipe does, nor
/// following a link, and looked at on the open file.
pub fn open_regular(path: &Path) -> io::Result<std::fs::File> {
    open_regular_as(path, OpenOptions::new().read(true))
}

/// `open_regular`, to add to its end too.
pub(crate) fn open_regular_to_add(path: &Path) -> io::Result<std::fs::File> {
    open_regular_as(path, OpenOptions::new().read(true).append(true))
}

fn open_regular_as(path: &Path, options: &mut OpenOptions) -> io::Result<std::fs::File> {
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
    parse(&read_bounded(file, MAX_BYTES)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn read_bytes(path: &Path) -> io::Result<Vec<u8>> {
    read_limited(path, MAX_BYTES)
}

fn read_limited(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    read_bounded(open_regular(path)?, limit)
}

fn read_bounded(file: std::fs::File, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds {} KiB", limit / 1024),
        ));
    }
    Ok(bytes)
}

/// Return whether this call created the portable file. Existing proposals are
/// compared as typed values so hand-formatted JSON survives repeated adoption.
/// Replaces the workspace's saved proposal with `next`, only while it is still `previous`:
/// a draft changed in setup is saved over the draft it was loaded from, and a file someone
/// changed meanwhile is left alone and said to have changed.
pub fn replace(root: &Path, previous: &Proposal, next: &Proposal) -> io::Result<()> {
    let source = path(root);
    if &read_file(&source)? != previous {
        return Err(io::Error::other(
            "the saved proposal changed while it was being reviewed",
        ));
    }
    let mut bytes = serde_json::to_vec_pretty(next)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        bytes = serde_json::to_vec(next)?;
    }
    parse(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let dir = harness_dir(root)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".harness-")
        .tempfile_in(&dir)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(root.join(FILE_NAME)).map_err(|e| e.error)?;
    #[cfg(unix)]
    std::fs::File::open(&dir)?.sync_all()?;
    retire_legacy(root, &source)
}

pub fn save(root: &Path, proposal: &Proposal) -> io::Result<bool> {
    // One still at the root holding this proposal is moved into .cellix, as an unchanged
    // save there is no save at all; one holding another is the one already there, as before.
    let source = path(root);
    if source == root.join(LEGACY_FILE_NAME) && read_file(&source).is_ok_and(|p| &p == proposal) {
        replace(root, proposal, proposal)?;
        return Ok(false);
    }
    let target = root.join(FILE_NAME);
    let existing = || -> io::Result<bool> {
        if &read_file(&path(root))? == proposal {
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
    let dir = harness_dir(root)?;
    let mut staged = tempfile::Builder::new()
        .prefix(".harness-")
        .tempfile_in(&dir)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&target) {
        Ok(_) => {
            #[cfg(unix)]
            std::fs::File::open(&dir)?.sync_all()?;
            Ok(true)
        }
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => existing(),
        Err(error) => Err(error.error),
    }
}

#[cfg(test)]
mod file_place_tests {
    use super::*;

    fn proposal(objective: &str) -> Proposal {
        preview(objective, &["publication"], &[], None).unwrap()
    }

    /// A harness is saved in `.cellix`, beside its draft and roles; one a project kept at
    /// its root before is read there until a save moves it in, and the root's is taken away.
    #[test]
    fn the_harness_is_kept_in_cellix_and_one_at_the_root_moves_in_on_save() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = proposal("Write the paper");
        assert!(save(root, &first).unwrap(), "saved");
        assert!(root.join(".cellix/harness.json").is_file(), "in .cellix");
        assert!(!root.join(LEGACY_FILE_NAME).exists(), "nothing at the root");
        assert_eq!(read_file(&path(root)).unwrap(), first);

        // A project from before: only the root's file.
        let old = tempfile::tempdir().unwrap();
        let root = old.path();
        let bytes = serde_json::to_vec_pretty(&first).unwrap();
        std::fs::write(root.join(LEGACY_FILE_NAME), &bytes).unwrap();
        assert_eq!(path(root), root.join(LEGACY_FILE_NAME), "read where it is");
        assert_eq!(read_file(&path(root)).unwrap(), first);
        // A different proposal saved over it is refused, as it always was.
        let other = proposal("Write another paper");
        let refused = save(root, &other).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(root.join(LEGACY_FILE_NAME).exists(), "left alone");
        // The same one saved again moves it in.
        assert!(!save(root, &first).unwrap(), "nothing new");
        assert!(!root.join(LEGACY_FILE_NAME).exists(), "the root's is gone");
        assert_eq!(read_file(&root.join(FILE_NAME)).unwrap(), first);

        // Replacing a root's file writes the new one in .cellix and takes the old away.
        let old = tempfile::tempdir().unwrap();
        let root = old.path();
        std::fs::write(root.join(LEGACY_FILE_NAME), &bytes).unwrap();
        replace(root, &first, &other).unwrap();
        assert!(!root.join(LEGACY_FILE_NAME).exists());
        assert_eq!(read_file(&path(root)).unwrap(), other);
    }

    /// A `.cellix` that's a link elsewhere is neither written into nor shared from.
    #[cfg(unix)]
    #[test]
    fn a_linked_cellix_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(".cellix")).unwrap();
        assert!(save(dir.path(), &proposal("Write the paper")).is_err());
        assert!(
            !elsewhere.path().join("harness.json").exists(),
            "nothing written there"
        );
        assert!(!dir_is_own(dir.path()));
    }
}
