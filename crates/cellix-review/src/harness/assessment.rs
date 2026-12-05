//! A bounded inventory for adoption. Only the portable proposal is parsed.
use super::{FILE_NAME, read_file};
use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct Assessment {
    pub observed_paths: Vec<&'static str>,
    pub unavailable_paths: Vec<&'static str>,
    pub existing_proposal: &'static str,
    pub inferred_modules: Vec<Recommendation>,
    unknown: [&'static str; 3],
}

#[derive(Serialize)]
pub struct Recommendation {
    pub module: &'static str,
    pub reason: &'static str,
}

#[derive(Clone, Copy)]
enum Kind {
    File,
    Directory,
    Either,
}

fn marker(root: &Path, relative: &str, kind: Kind) -> io::Result<bool> {
    let mut path = PathBuf::from(root);
    let mut components = Path::new(relative).components().peekable();
    while let Some(component) = components.next() {
        path.push(component);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err(io::Error::other("reparse point"));
            }
        }
        if meta.is_symlink() {
            return Err(io::Error::other("symbolic link"));
        }
        if components.peek().is_none() {
            return Ok(match kind {
                Kind::File => meta.is_file(),
                Kind::Directory => meta.is_dir(),
                Kind::Either => meta.is_file() || meta.is_dir(),
            });
        }
        if !meta.is_dir() {
            return Ok(false);
        }
    }
    Ok(false)
}

/// Work only from the fixed source names used for adoption. A runs directory
/// suggests a methodology; assessing a project never certifies a run or an outcome.
pub fn assess(root: &Path) -> Assessment {
    use Kind::{Directory, Either, File};
    let mut observed = Vec::new();
    let mut unavailable = Vec::new();
    let markers = [
        (".git", Either),
        ("README.md", File),
        ("AGENTS.md", File),
        ("CLAUDE.md", File),
        ("Cargo.toml", File),
        ("pyproject.toml", File),
        ("package.json", File),
        (".storybook", Directory),
        ("docs/PRODUCT-PLAN.md", File),
        ("docs/DECISIONS.md", File),
        ("DECISIONS.md", File),
        ("docs/PROGRESS.md", File),
        ("PROGRESS.md", File),
        (".cellix/todos.jsonl", File),
        (crate::compass::LOG, File),
        ("runs", Directory),
        ("runs/reference.json", File),
        ("paper/main.tex", File),
    ];
    for (name, kind) in markers.into_iter().chain(
        crate::compass::PLAN_FILES
            .into_iter()
            .map(|name| (name, File)),
    ) {
        match marker(root, name, kind) {
            Ok(true) => observed.push(name),
            Ok(false) => (),
            Err(_) => unavailable.push(name),
        }
    }
    let existing_proposal = match read_file(&root.join(FILE_NAME)) {
        Ok(_) => {
            observed.push(FILE_NAME);
            "valid"
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => "absent",
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            observed.push(FILE_NAME);
            "invalid"
        }
        Err(_) => {
            unavailable.push(FILE_NAME);
            "unavailable"
        }
    };
    let mut inferred = Vec::new();
    let mut suggest = |module, reason| inferred.push(Recommendation { module, reason });
    if observed.contains(&".storybook") {
        suggest(
            "ui",
            "A .storybook directory suggests component and visual review.",
        );
    } else if ["Cargo.toml", "pyproject.toml", "package.json"]
        .iter()
        .any(|name| observed.contains(name))
    {
        suggest(
            "engineering",
            "A package manifest suggests engineering work.",
        );
    }
    if observed.contains(&"paper/main.tex") {
        suggest(
            "publication",
            "The Compass manuscript entry point suggests a publication deliverable.",
        );
    } else if observed.contains(&"runs") {
        suggest(
            "science",
            "The Compass runs directory suggests experiments.",
        );
    }
    Assessment {
        observed_paths: observed,
        unavailable_paths: unavailable,
        existing_proposal,
        inferred_modules: inferred,
        unknown: [
            "current project objective",
            "current acceptance criteria",
            "outcomes accepted against evidence",
        ],
    }
}
