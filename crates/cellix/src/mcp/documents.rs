//! Immutable launcher grants resolve aliases to selected project documentation.
//! A continuation names the digest it follows so edits cannot splice two versions.
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

pub(super) const PREFIX: &str = "cellix://workspace/documents/";
const PAGE_BYTES: usize = 8 * 1024;

pub(super) fn grant(
    documents: &mut BTreeMap<String, String>,
    choice: Option<&str>,
) -> io::Result<()> {
    let (alias, path) = choice
        .and_then(|s| s.split_once('='))
        .ok_or_else(|| io::Error::other("expected NAME=workspace-relative.md"))?;
    if documents.len() >= 16
        || documents.contains_key(alias)
        || !cellix_review::todos::external::valid_name(alias)
        || !path.to_ascii_lowercase().ends_with(".md")
        || path.len() > 512
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('.') || p.contains('\\'))
    {
        return Err(io::Error::other(
            "select a distinct document name and workspace-relative Markdown path",
        ));
    }
    documents.insert(alias.into(), path.into());
    Ok(())
}

pub(super) fn read(grants: &BTreeMap<String, String>, uri: &str) -> Option<String> {
    let resource = uri.strip_prefix(PREFIX)?;
    let (alias, continuation) = resource
        .split_once('?')
        .map_or((resource, None), |(a, b)| (a, Some(b)));
    let path = grants.get(alias)?;
    let (file, text) =
        cellix::harness_revisions::reviews::shared_document(Path::new("."), path).ok()?;
    let offset = match continuation {
        None => 0,
        Some(query) => {
            let (digest, bytes) = query.strip_prefix("revision=")?.split_once("&offset=")?;
            if digest != file.sha256 {
                return None;
            }
            bytes.parse::<usize>().ok()?
        }
    };
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let mut end = offset.saturating_add(PAGE_BYTES).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let next = (end < text.len())
        .then(|| format!("{PREFIX}{alias}?revision={}&offset={end}", file.sha256));
    serde_json::to_string(
        &serde_json::json!({"source":"workspace_document","path":path,"sha256":file.sha256,
        "offset_bytes":offset,"total_bytes":text.len(),"text":&text[offset..end],"next":next}),
    )
    .ok()
}
